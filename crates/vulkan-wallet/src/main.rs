use std::{env, path::PathBuf, process};
use vulkan_core::{address::Network, parse_transaction};
use vulkan_wallet::Wallet;
use zeroize::Zeroizing;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let Some(command) = args.next() else {
        return Err(usage().to_owned());
    };
    match command.as_str() {
        "new" => {
            let network = parse_network(&required(&mut args, "network")?)?;
            let path = PathBuf::from(required(&mut args, "wallet file")?);
            ensure_no_extra_args(args)?;
            let password = prompt_new_password()?;
            let address = Wallet::create(&path, network, &password)?;
            println!("{address}");
            eprintln!("Encrypted wallet created at {}", path.display());
        }
        "address" => {
            let path = PathBuf::from(required(&mut args, "wallet file")?);
            ensure_no_extra_args(args)?;
            let password = prompt_password()?;
            let wallet = Wallet::open(&path, &password)?;
            println!("{}", wallet.address()?);
        }
        "sign-input" => {
            let path = PathBuf::from(required(&mut args, "wallet file")?);
            let raw_transaction = hex::decode(required(&mut args, "transaction hex")?)
                .map_err(|error| format!("invalid transaction hex: {error}"))?;
            let input_index = required(&mut args, "input index")?
                .parse::<usize>()
                .map_err(|error| format!("invalid input index: {error}"))?;
            let previous_script = hex::decode(required(&mut args, "previous script hex")?)
                .map_err(|error| format!("invalid previous script hex: {error}"))?;
            ensure_no_extra_args(args)?;
            let password = prompt_password()?;
            let wallet = Wallet::open(&path, &password)?;
            let mut transaction = parse_transaction(&raw_transaction)
                .map_err(|error| format!("invalid transaction: {error}"))?;
            wallet.sign_p2pkh_input(&mut transaction, input_index, &previous_script)?;
            println!(
                "{}",
                hex::encode(wallet.signed_transaction_bytes(&transaction))
            );
        }
        _ => return Err(usage().to_owned()),
    }
    Ok(())
}

fn required(args: &mut impl Iterator<Item = String>, name: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("missing {name}\n{}", usage()))
}

fn ensure_no_extra_args(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    if args.next().is_some() {
        return Err(format!("too many arguments\n{}", usage()));
    }
    Ok(())
}

fn parse_network(name: &str) -> Result<Network, String> {
    match name {
        "mainnet" => Ok(Network::Mainnet),
        "testnet" => Ok(Network::Testnet),
        _ => Err("network must be `mainnet` or `testnet`".to_owned()),
    }
}

fn prompt_password() -> Result<Zeroizing<String>, String> {
    rpassword::prompt_password("Wallet password: ")
        .map(Zeroizing::new)
        .map_err(|error| format!("could not read wallet password: {error}"))
}

fn prompt_new_password() -> Result<Zeroizing<String>, String> {
    let password = prompt_password()?;
    let confirmation = rpassword::prompt_password("Confirm password: ")
        .map(Zeroizing::new)
        .map_err(|error| format!("could not read password confirmation: {error}"))?;
    if *password != *confirmation {
        return Err("wallet passwords do not match".to_owned());
    }
    Ok(password)
}

fn usage() -> &'static str {
    "Usage:\n  vulkan-wallet new <mainnet|testnet> <wallet-file>\n  vulkan-wallet address <wallet-file>\n  vulkan-wallet sign-input <wallet-file> <transaction-hex> <input-index> <previous-script-hex>"
}
