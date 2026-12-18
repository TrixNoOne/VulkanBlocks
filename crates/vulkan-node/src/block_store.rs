use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};
use vulkan_core::{
    block::Block,
    chain::{AcceptStatus, Chain},
    params::MAX_BLOCK_SIZE,
};

const RECORD_MAGIC: &[u8; 8] = b"VULBLK01";
const CHECKSUM_SIZE: usize = 32;
const RECORD_HEADER_SIZE: usize = RECORD_MAGIC.len() + 4 + CHECKSUM_SIZE;

pub struct BlockStore {
    file: File,
}

impl BlockStore {
    pub fn open(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }

        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let valid_length = scan_records(&mut file, |_| Ok(()))?;
        if file.metadata()?.len() != valid_length {
            file.set_len(valid_length)?;
            file.sync_data()?;
        }
        file.seek(SeekFrom::End(0))?;
        Ok(Self { file })
    }

    pub fn replay(&mut self, chain: &mut Chain, now: u64) -> io::Result<()> {
        scan_records(&mut self.file, |raw| {
            let block = Block::from_bytes(raw).map_err(invalid_data)?;
            let result = chain.accept_block(block, now);
            if result.status != AcceptStatus::Accepted {
                return Err(invalid_data(format!(
                    "stored block at height {} rejected during replay: {}",
                    result.tip_height.saturating_add(1),
                    result.reason
                )));
            }
            Ok(())
        })?;
        Ok(())
    }

    pub fn append(&mut self, block: &Block) -> io::Result<()> {
        let raw = block.serialize();
        if raw.is_empty() || raw.len() > MAX_BLOCK_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "block size is outside storage limits",
            ));
        }
        let length = u32::try_from(raw.len()).map_err(invalid_data)?;
        let checksum = Sha256::digest(&raw);
        let start = self.file.metadata()?.len();
        let write_result = (|| {
            self.file.seek(SeekFrom::Start(start))?;
            self.file.write_all(RECORD_MAGIC)?;
            self.file.write_all(&length.to_le_bytes())?;
            self.file.write_all(&checksum)?;
            self.file.write_all(&raw)?;
            self.file.sync_data()
        })();

        if let Err(error) = write_result {
            if let Err(rollback_error) = self
                .file
                .set_len(start)
                .and_then(|()| self.file.sync_data())
            {
                return Err(io::Error::other(format!(
                    "block append failed ({error}); truncating partial record failed ({rollback_error})"
                )));
            }
            return Err(error);
        }
        Ok(())
    }
}

fn scan_records(
    file: &mut File,
    mut visit: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<u64> {
    file.seek(SeekFrom::Start(0))?;
    let mut valid_length = 0u64;
    loop {
        let mut first_byte = [0; 1];
        if file.read(&mut first_byte)? == 0 {
            return Ok(valid_length);
        }

        let mut header = [0; RECORD_HEADER_SIZE];
        header[0] = first_byte[0];
        match file.read_exact(&mut header[1..]) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(valid_length),
            Err(error) => return Err(error),
        }
        if &header[..RECORD_MAGIC.len()] != RECORD_MAGIC {
            return Err(invalid_data(format!(
                "invalid block-store record magic at byte {valid_length}"
            )));
        }

        let length_start = RECORD_MAGIC.len();
        let mut length_bytes = [0; 4];
        length_bytes.copy_from_slice(&header[length_start..length_start + 4]);
        let length = u32::from_le_bytes(length_bytes) as usize;
        if length == 0 || length > MAX_BLOCK_SIZE {
            return Err(invalid_data(format!(
                "invalid block-store record length {length} at byte {valid_length}"
            )));
        }

        let checksum_start = length_start + 4;
        let expected_checksum = &header[checksum_start..];
        let mut raw = vec![0; length];
        match file.read_exact(&mut raw) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(valid_length),
            Err(error) => return Err(error),
        }
        let actual_checksum = Sha256::digest(&raw);
        if actual_checksum[..] != expected_checksum[..] {
            return Err(invalid_data(format!(
                "block-store checksum mismatch at byte {valid_length}"
            )));
        }

        visit(&raw)?;
        valid_length = valid_length
            .checked_add((RECORD_HEADER_SIZE + length) as u64)
            .ok_or_else(|| invalid_data("block-store length overflow"))?;
    }
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use vulkan_core::chain::ChainConfig;

    fn temporary_path() -> PathBuf {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "vulkan-block-store-{}-{}.dat",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn fixture_block() -> Block {
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/regtest_block.json")).unwrap();
        Block::from_bytes(&hex::decode(vector["block_hex"].as_str().unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn accepted_blocks_replay_to_the_same_tip_after_reopen() {
        let path = temporary_path();
        let mut chain = Chain::new(ChainConfig::regtest().unwrap()).unwrap();
        let block = fixture_block();
        let now = block.header.timestamp();
        let mut store = BlockStore::open(&path).unwrap();

        let result = chain.accept_block_with_persistence(block.clone(), now, |block| {
            store.append(block).map_err(|error| error.to_string())
        });
        assert_eq!(result.status, AcceptStatus::Accepted);
        let expected_tip = chain.snapshot().unwrap().tip_hash;

        drop(store);
        let mut restored = Chain::new(ChainConfig::regtest().unwrap()).unwrap();
        let mut reopened = BlockStore::open(&path).unwrap();
        reopened.replay(&mut restored, now).unwrap();
        assert_eq!(restored.snapshot().unwrap().tip_hash, expected_tip);

        drop(reopened);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn opening_truncates_an_incomplete_final_record() {
        let path = temporary_path();
        let mut store = BlockStore::open(&path).unwrap();
        store.append(&fixture_block()).unwrap();
        drop(store);

        let original_length = fs::metadata(&path).unwrap().len();
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"VULBLK01\x10\x00")
            .unwrap();
        let mut reopened = BlockStore::open(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), original_length);
        reopened.append(&fixture_block()).unwrap();

        drop(reopened);
        fs::remove_file(path).unwrap();
    }
}
