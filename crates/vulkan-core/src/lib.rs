use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[cfg(feature = "python")]
use pyo3::{prelude::*, types::PyBytes};

pub mod address;
pub mod block;
pub mod chain;
pub mod difficulty;
pub mod genesis;
pub mod params;
pub mod script;

pub use params::MAX_MONEY;
const MAX_SCRIPT_SIZE: usize = 10_000;
const MIN_COINBASE_SCRIPT_SIG: usize = 2;
const MAX_COINBASE_SCRIPT_SIG: usize = 100;
#[cfg(feature = "python")]
const UINT32_MAX: u64 = u32::MAX as u64;

// Double SHA-256 hash
pub fn double_sha256(data: &[u8]) -> Vec<u8> {
    let mut h1 = Sha256::new();
    h1.update(data);
    let first = h1.finalize().to_vec();
    let mut h2 = Sha256::new();
    h2.update(&first);
    h2.finalize().to_vec()
}

// Bitcoin-style canonical CompactSize encoding.
pub fn encode_varint(value: u64) -> Vec<u8> {
    if value < 0xFD {
        return vec![value as u8];
    }
    if value <= 0xFFFF {
        let mut v = vec![0xfd];
        v.extend_from_slice(&value.to_le_bytes()[..2]);
        v
    } else if value <= 0xFFFFFFFF {
        let mut v = vec![0xfe];
        v.extend_from_slice(&value.to_le_bytes()[..4]);
        v
    } else {
        let mut v = vec![0xff];
        v.extend_from_slice(&value.to_le_bytes());
        v
    }
}

pub(crate) struct ByteReader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    pub(crate) fn read(&mut self, size: usize) -> Result<&'a [u8], String> {
        let end = self.offset.checked_add(size).ok_or("data too short")?;
        let bytes = self.data.get(self.offset..end).ok_or("data too short")?;
        self.offset = end;
        Ok(bytes)
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.read(4)?.try_into().map_err(|_| "data too short")?,
        ))
    }

    pub(crate) fn read_u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(
            self.read(8)?.try_into().map_err(|_| "data too short")?,
        ))
    }

    pub(crate) fn read_varint(&mut self) -> Result<u64, String> {
        let marker = self.read(1)?[0];
        let value = match marker {
            0x00..=0xFC => return Ok(marker as u64),
            0xFD => {
                u16::from_le_bytes(self.read(2)?.try_into().map_err(|_| "data too short")?) as u64
            }
            0xFE => self.read_u32()? as u64,
            0xFF => self.read_u64()?,
        };
        let minimum = match marker {
            0xFD => 0xFD,
            0xFE => 0x1_0000,
            _ => 0x1_0000_0000,
        };
        if value < minimum {
            return Err("non-canonical varint".to_string());
        }
        Ok(value)
    }

    pub(crate) fn read_bytes(&mut self) -> Result<Vec<u8>, String> {
        let size = usize::try_from(self.read_varint()?).map_err(|_| "data too short")?;
        Ok(self.read(size)?.to_vec())
    }

    pub(crate) fn expect_end(&self) -> Result<(), String> {
        if self.offset == self.data.len() {
            Ok(())
        } else {
            Err("trailing data".to_string())
        }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.data.len() - self.offset
    }
}

pub fn encode_coinbase_height(height: u32) -> Vec<u8> {
    let mut encoded = if height == 0 {
        vec![0]
    } else {
        let bytes = height.to_le_bytes();
        let mut size = bytes.len();
        while size > 1 && bytes[size - 1] == 0 {
            size -= 1;
        }
        let mut raw = bytes[..size].to_vec();
        if raw[size - 1] & 0x80 != 0 {
            raw.push(0);
        }
        let mut script = vec![raw.len() as u8];
        script.extend_from_slice(&raw);
        script
    };
    encoded.resize(encoded.len().max(MIN_COINBASE_SCRIPT_SIG), 0);
    encoded
}

pub fn decode_coinbase_height(script_sig: &[u8]) -> Result<u32, String> {
    if script_sig.len() < MIN_COINBASE_SCRIPT_SIG {
        return Err("coinbase script_sig too short".to_string());
    }
    if script_sig.len() > MAX_COINBASE_SCRIPT_SIG {
        return Err("coinbase script_sig too long".to_string());
    }
    let size = script_sig[0] as usize;
    if size == 0 {
        return Ok(0);
    }
    if size > 5 {
        return Err("coinbase height missing".to_string());
    }
    let raw = script_sig
        .get(1..1 + size)
        .ok_or("truncated coinbase height")?;
    if raw[size - 1] & 0x80 != 0 {
        return Err("negative coinbase height".to_string());
    }
    if raw == b"\x00" || (size > 1 && raw[size - 1] == 0 && raw[size - 2] & 0x80 == 0) {
        return Err("non-minimal coinbase height".to_string());
    }
    if size == 5 && raw[4] != 0 {
        return Err("coinbase height out of range".to_string());
    }
    let mut height_bytes = [0u8; 4];
    let value_size = size.min(4);
    height_bytes[..value_size].copy_from_slice(&raw[..value_size]);
    Ok(u32::from_le_bytes(height_bytes))
}

// === TxIn ===

#[cfg_attr(feature = "python", pyclass(name = "TxIn", frozen, subclass))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PyTxIn {
    pub prev_txid: Vec<u8>,
    pub prev_index: u32,
    pub script_sig: Vec<u8>,
    pub sequence: u32,
}

impl PyTxIn {
    fn is_null(&self) -> bool {
        self.prev_txid == vec![0u8; 32] && self.prev_index == 0xFFFFFFFF
    }

    fn serialize(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&self.prev_txid);
        raw.extend_from_slice(&self.prev_index.to_le_bytes());
        raw.extend(encode_varint(self.script_sig.len() as u64));
        raw.extend_from_slice(&self.script_sig);
        raw.extend_from_slice(&self.sequence.to_le_bytes());
        raw
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl PyTxIn {
    #[new]
    fn new(
        prev_txid: Vec<u8>,
        prev_index: u64,
        script_sig: Vec<u8>,
        sequence: u64,
    ) -> PyResult<Self> {
        if prev_txid.len() != 32 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "prev_txid must be 32 bytes",
            ));
        }
        if prev_index > 0xFFFFFFFF {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "prev_index out of range",
            ));
        }
        if sequence > 0xFFFFFFFF {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "sequence out of range",
            ));
        }
        if script_sig.len() > MAX_SCRIPT_SIZE {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "script_sig too large",
            ));
        }
        Ok(PyTxIn {
            prev_txid,
            prev_index: prev_index as u32,
            script_sig,
            sequence: sequence as u32,
        })
    }

    #[getter]
    fn prev_txid(&self) -> Vec<u8> {
        self.prev_txid.clone()
    }
    #[getter]
    fn prev_index(&self) -> u64 {
        self.prev_index as u64
    }
    #[getter]
    fn script_sig(&self) -> Vec<u8> {
        self.script_sig.clone()
    }
    #[getter]
    fn sequence(&self) -> u64 {
        self.sequence as u64
    }

    #[pyo3(name = "is_null")]
    fn py_is_null(&self) -> bool {
        self.is_null()
    }

    #[pyo3(name = "serialize")]
    fn py_serialize(&self) -> Vec<u8> {
        self.serialize()
    }

    #[staticmethod]
    fn from_bytes(data: &Bound<'_, PyBytes>) -> PyResult<Self> {
        let mut reader = ByteReader::new(data.as_bytes());
        let txin = read_txin(&mut reader).map_err(pyo3::exceptions::PyValueError::new_err)?;
        reader
            .expect_end()
            .map_err(pyo3::exceptions::PyValueError::new_err)?;
        Ok(txin)
    }

    fn __str__(&self) -> String {
        let hex: String = self
            .prev_txid
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        format!("TxIn({}, {})", hex, self.prev_index)
    }
}

// === TxOut ===

#[cfg_attr(feature = "python", pyclass(name = "TxOut", frozen, subclass))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PyTxOut {
    pub value: u64,
    pub script_pubkey: Vec<u8>,
}

impl PyTxOut {
    fn serialize(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&self.value.to_le_bytes());
        raw.extend(encode_varint(self.script_pubkey.len() as u64));
        raw.extend_from_slice(&self.script_pubkey);
        raw
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl PyTxOut {
    #[new]
    fn new(value: u64, script_pubkey: Vec<u8>) -> PyResult<Self> {
        if value > MAX_MONEY {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "value {} exceeds MAX_MONEY {}",
                value, MAX_MONEY
            )));
        }
        if script_pubkey.len() > MAX_SCRIPT_SIZE {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "script_pubkey too large",
            ));
        }
        Ok(PyTxOut {
            value,
            script_pubkey,
        })
    }

    #[getter]
    fn value(&self) -> u64 {
        self.value
    }
    #[getter]
    fn script_pubkey(&self) -> Vec<u8> {
        self.script_pubkey.clone()
    }

    #[pyo3(name = "serialize")]
    fn py_serialize(&self) -> Vec<u8> {
        self.serialize()
    }

    #[staticmethod]
    fn from_reader(data: &Bound<'_, PyBytes>) -> PyResult<Self> {
        let mut reader = ByteReader::new(data.as_bytes());
        let txout = read_txout(&mut reader).map_err(pyo3::exceptions::PyValueError::new_err)?;
        reader
            .expect_end()
            .map_err(pyo3::exceptions::PyValueError::new_err)?;
        Ok(txout)
    }

    fn __str__(&self) -> String {
        format!(
            "TxOut(value={}, script_pubkey_len={})",
            self.value,
            self.script_pubkey.len()
        )
    }
}

// === Transaction ===

#[cfg_attr(feature = "python", pyclass(name = "Transaction", frozen, subclass))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PyTx {
    pub version: u32,
    pub inputs: Vec<PyTxIn>,
    pub outputs: Vec<PyTxOut>,
    pub lock_time: u32,
}

impl PyTx {
    fn is_coinbase(&self) -> bool {
        self.inputs.len() == 1 && self.inputs[0].is_null()
    }

    fn serialize(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&self.version.to_le_bytes());
        raw.extend(encode_varint(self.inputs.len() as u64));
        for input in &self.inputs {
            raw.extend(input.serialize());
        }
        raw.extend(encode_varint(self.outputs.len() as u64));
        for output in &self.outputs {
            raw.extend(output.serialize());
        }
        raw.extend_from_slice(&self.lock_time.to_le_bytes());
        raw
    }

    fn validate(&self) -> Result<(), String> {
        if self.inputs.is_empty() {
            return Err("transaction has no inputs".to_owned());
        }
        if self.outputs.is_empty() {
            return Err("transaction has no outputs".to_owned());
        }
        if self.is_coinbase() {
            decode_coinbase_height(&self.inputs[0].script_sig)?;
        } else {
            let mut outpoints = HashSet::new();
            for input in &self.inputs {
                if input.prev_txid == vec![0u8; 32] {
                    return Err("null prevout only allowed in coinbase".to_owned());
                }
                if !outpoints.insert((input.prev_txid.as_slice(), input.prev_index)) {
                    return Err("duplicate inputs".to_owned());
                }
            }
        }
        self.outputs.iter().try_fold(0u64, |total, output| {
            total
                .checked_add(output.value)
                .filter(|value| *value <= MAX_MONEY)
                .ok_or_else(|| "outputs exceed MAX_MONEY".to_owned())
        })?;
        Ok(())
    }

    pub fn fee(&self, input_values: Vec<u64>) -> Result<u64, String> {
        if input_values.len() != self.inputs.len() {
            return Err("input_values length mismatch".to_owned());
        }
        let total_in = input_values.into_iter().try_fold(0u64, |total, value| {
            if value > MAX_MONEY {
                return Err("input value out of range".to_owned());
            }
            total
                .checked_add(value)
                .ok_or_else(|| "input value out of range".to_owned())
        })?;
        let total_out = self.outputs.iter().try_fold(0u64, |total, output| {
            total
                .checked_add(output.value)
                .ok_or_else(|| "outputs exceed MAX_MONEY".to_owned())
        })?;
        total_in
            .checked_sub(total_out)
            .ok_or_else(|| "inputs below outputs".to_owned())
    }
}

#[cfg(feature = "python")]
#[pymethods]
impl PyTx {
    #[new]
    fn new(
        py: Python<'_>,
        version: u64,
        inputs: Vec<Py<PyTxIn>>,
        outputs: Vec<Py<PyTxOut>>,
        lock_time: u64,
    ) -> PyResult<Self> {
        if version > 0xFFFFFFFF {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "version out of range",
            ));
        }
        if lock_time > 0xFFFFFFFF {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "lock_time out of range",
            ));
        }
        Ok(PyTx {
            version: version as u32,
            inputs: inputs.iter().map(|txin| txin.borrow(py).clone()).collect(),
            outputs: outputs
                .iter()
                .map(|txout| txout.borrow(py).clone())
                .collect(),
            lock_time: lock_time as u32,
        })
    }

    #[getter]
    fn version(&self) -> u64 {
        self.version as u64
    }
    #[getter]
    fn inputs(&self, py: Python<'_>) -> PyResult<Vec<Py<PyTxIn>>> {
        self.inputs
            .iter()
            .map(|txin| Py::new(py, txin.clone()))
            .collect()
    }
    #[getter]
    fn outputs(&self, py: Python<'_>) -> PyResult<Vec<Py<PyTxOut>>> {
        self.outputs
            .iter()
            .map(|txout| Py::new(py, txout.clone()))
            .collect()
    }
    #[getter]
    fn lock_time(&self) -> u64 {
        self.lock_time as u64
    }

    #[pyo3(name = "is_coinbase")]
    fn py_is_coinbase(&self) -> bool {
        self.is_coinbase()
    }

    #[pyo3(name = "txid")]
    fn py_txid(&self) -> String {
        hex::encode(transaction_id(self))
    }

    #[pyo3(name = "serialize")]
    fn py_serialize(&self) -> Vec<u8> {
        self.serialize()
    }

    #[staticmethod]
    fn from_bytes(data: &Bound<'_, PyBytes>) -> PyResult<Self> {
        parse_transaction(data.as_bytes()).map_err(pyo3::exceptions::PyValueError::new_err)
    }

    #[pyo3(name = "validate")]
    fn py_validate(&self) -> PyResult<()> {
        self.validate()
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    #[pyo3(name = "fee")]
    fn py_fee(&self, input_values: Vec<u64>) -> PyResult<u64> {
        self.fee(input_values)
            .map_err(pyo3::exceptions::PyValueError::new_err)
    }

    fn __str__(&self) -> String {
        format!(
            "Tx({}, inputs={}, outputs={})",
            self.version,
            self.inputs.len(),
            self.outputs.len()
        )
    }
}

fn read_txin(reader: &mut ByteReader<'_>) -> Result<PyTxIn, String> {
    let prev_txid = reader.read(32)?.to_vec();
    let prev_index = reader.read_u32()?;
    let script_sig = reader.read_bytes()?;
    if script_sig.len() > MAX_SCRIPT_SIZE {
        return Err("script_sig too large".to_string());
    }
    let sequence = reader.read_u32()?;
    Ok(PyTxIn {
        prev_txid,
        prev_index,
        script_sig,
        sequence,
    })
}

fn read_txout(reader: &mut ByteReader<'_>) -> Result<PyTxOut, String> {
    let value = reader.read_u64()?;
    if value > MAX_MONEY {
        return Err("value exceeds MAX_MONEY".to_string());
    }
    let script_pubkey = reader.read_bytes()?;
    if script_pubkey.len() > MAX_SCRIPT_SIZE {
        return Err("script_pubkey too large".to_string());
    }
    Ok(PyTxOut {
        value,
        script_pubkey,
    })
}

pub(crate) fn parse_transaction_from_reader(reader: &mut ByteReader<'_>) -> Result<PyTx, String> {
    let version = reader.read_u32()?;
    let input_count = usize::try_from(reader.read_varint()?).map_err(|_| "data too short")?;
    if input_count > reader.data.len().saturating_sub(reader.offset) / 41 {
        return Err("data too short".to_string());
    }
    let mut inputs = Vec::with_capacity(input_count);
    for _ in 0..input_count {
        inputs.push(read_txin(reader)?);
    }
    let output_count = usize::try_from(reader.read_varint()?).map_err(|_| "data too short")?;
    if output_count > reader.data.len().saturating_sub(reader.offset) / 9 {
        return Err("data too short".to_string());
    }
    let mut outputs = Vec::with_capacity(output_count);
    for _ in 0..output_count {
        outputs.push(read_txout(reader)?);
    }
    let lock_time = reader.read_u32()?;
    Ok(PyTx {
        version,
        inputs,
        outputs,
        lock_time,
    })
}

pub fn parse_transaction(data: &[u8]) -> Result<PyTx, String> {
    let mut reader = ByteReader::new(data);
    let transaction = parse_transaction_from_reader(&mut reader)?;
    reader.expect_end()?;
    Ok(transaction)
}

pub fn serialize_transaction(transaction: &PyTx) -> Vec<u8> {
    transaction.serialize()
}

pub fn transaction_id(transaction: &PyTx) -> [u8; 32] {
    let digest = double_sha256(&serialize_transaction(transaction));
    let mut txid = [0; 32];
    txid.copy_from_slice(&digest);
    txid
}

pub fn transaction_is_coinbase(transaction: &PyTx) -> bool {
    transaction.is_coinbase()
}

pub fn validate_transaction(transaction: &PyTx) -> Result<(), String> {
    transaction.validate()
}

#[cfg(feature = "python")]
#[pyfunction]
fn encode_coinbase_height_py(height: u64) -> PyResult<Vec<u8>> {
    if height > UINT32_MAX {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "height out of range",
        ));
    }
    Ok(encode_coinbase_height(height as u32))
}

#[cfg(feature = "python")]
#[pyfunction]
fn decode_coinbase_height_py(script_sig: &Bound<'_, PyBytes>) -> PyResult<u32> {
    decode_coinbase_height(script_sig.as_bytes()).map_err(pyo3::exceptions::PyValueError::new_err)
}

// === Module initializer ===

#[cfg(feature = "python")]
#[pymodule]
fn vulkan_core(m: &Bound<'_, pyo3::types::PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(double_sha256_py, m)?)?;
    m.add_function(wrap_pyfunction!(encode_varint_py, m)?)?;
    m.add_function(wrap_pyfunction!(encode_coinbase_height_py, m)?)?;
    m.add_function(wrap_pyfunction!(decode_coinbase_height_py, m)?)?;
    m.add_function(wrap_pyfunction!(transaction_from_bytes, m)?)?;
    m.add_class::<PyTxIn>()?;
    m.add_class::<PyTxOut>()?;
    m.add_class::<PyTx>()?;
    Ok(())
}

// === Module-level functions ===

#[cfg(feature = "python")]
#[pyfunction]
fn double_sha256_py(data: &Bound<'_, PyBytes>) -> PyResult<String> {
    let d = data.as_bytes();
    let hash = double_sha256(d);
    let hex_str: String = hash.iter().map(|b| format!("{:02x}", b)).collect();
    Ok(hex_str)
}

#[cfg(feature = "python")]
#[pyfunction]
fn encode_varint_py(value: u64) -> Vec<u8> {
    encode_varint(value)
}

#[cfg(feature = "python")]
#[pyfunction]
fn transaction_from_bytes(data: &Bound<'_, PyBytes>) -> PyResult<PyTx> {
    parse_transaction(data.as_bytes()).map_err(pyo3::exceptions::PyValueError::new_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spend() -> PyTx {
        PyTx {
            version: 2,
            inputs: vec![PyTxIn {
                prev_txid: vec![0x11; 32],
                prev_index: 3,
                script_sig: vec![0xab; 253],
                sequence: u32::MAX,
            }],
            outputs: vec![PyTxOut {
                value: 1234,
                script_pubkey: vec![0x51],
            }],
            lock_time: 42,
        }
    }

    #[test]
    fn compact_size_is_canonical() {
        for value in [
            0,
            0xFC,
            0xFD,
            0xFFFF,
            0x1_0000,
            u32::MAX as u64,
            0x1_0000_0000,
            u64::MAX,
        ] {
            let encoded = encode_varint(value);
            assert_eq!(ByteReader::new(&encoded).read_varint().unwrap(), value);
        }
        for encoded in [
            &[0xFD, 0xFC, 0x00][..],
            &[0xFE, 0xFF, 0xFF, 0x00, 0x00][..],
            &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0][..],
        ] {
            assert!(ByteReader::new(encoded).read_varint().is_err());
        }
    }

    #[test]
    fn transaction_roundtrips_with_fixed_width_version_and_long_scripts() {
        let tx = spend();
        let encoded = tx.serialize();
        assert_eq!(&encoded[..4], &[2, 0, 0, 0]);
        let decoded = parse_transaction(&encoded).unwrap();
        assert_eq!(decoded.version, tx.version);
        assert_eq!(decoded.inputs[0].script_sig, tx.inputs[0].script_sig);
        assert_eq!(decoded.outputs[0].value, tx.outputs[0].value);
        assert_eq!(decoded.serialize(), encoded);
    }

    #[test]
    fn transaction_rejects_noncanonical_lengths_and_trailing_data() {
        let encoded = spend().serialize();
        let mut trailing = encoded.clone();
        trailing.push(0);
        assert!(parse_transaction(&trailing).is_err());

        let mut noncanonical = encoded;
        noncanonical.splice(4..5, [0xFD, 1, 0]);
        assert!(parse_transaction(&noncanonical).is_err());
    }

    #[test]
    fn coinbase_height_roundtrips_and_rejects_nonminimal_encoding() {
        for height in [0, 1, 127, 128, 255, 256, 0xFFFF, 0x10000, 1 << 31, u32::MAX] {
            assert_eq!(
                decode_coinbase_height(&encode_coinbase_height(height)).unwrap(),
                height
            );
        }
        assert!(decode_coinbase_height(&[2, 1, 0]).is_err());
        assert!(decode_coinbase_height(&[1, 0]).is_err());
    }

    #[test]
    fn transaction_validation_checks_outpoints_and_totals() {
        let duplicate = PyTx {
            inputs: vec![
                PyTxIn {
                    prev_txid: vec![1; 32],
                    prev_index: 0,
                    script_sig: vec![],
                    sequence: u32::MAX,
                },
                PyTxIn {
                    prev_txid: vec![1; 32],
                    prev_index: 0,
                    script_sig: vec![],
                    sequence: u32::MAX,
                },
            ],
            ..spend()
        };
        assert!(duplicate.validate().is_err());

        let over_limit = PyTx {
            outputs: vec![
                PyTxOut {
                    value: MAX_MONEY,
                    script_pubkey: vec![],
                },
                PyTxOut {
                    value: 1,
                    script_pubkey: vec![],
                },
            ],
            ..spend()
        };
        assert!(over_limit.validate().is_err());
    }

    #[test]
    fn fee_checks_input_amounts() {
        let tx = spend();
        assert_eq!(tx.fee(vec![2000]).unwrap(), 766);
        assert!(tx.fee(vec![1000]).is_err());
        assert!(tx.fee(vec![]).is_err());
    }
}
