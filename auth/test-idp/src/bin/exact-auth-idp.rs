#![forbid(unsafe_code)]

use exact_auth_test_idp::{IdpConfig, TestIdp};
use std::{env, io, thread};

fn main() -> io::Result<()> {
    let mut port = 0;
    let mut config = IdpConfig::default();
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let missing = || io::Error::other(format!("{flag} requires a value"));
        match flag.as_str() {
            "--port" => {
                let raw = args.next().ok_or_else(missing)?;
                port = raw
                    .parse()
                    .map_err(|_| io::Error::other("invalid --port"))?;
            }
            "--callback-scheme" => config
                .allowed_callback_schemes
                .push(args.next().ok_or_else(missing)?),
            "--account" => config.default_account = Some(args.next().ok_or_else(missing)?),
            "--wrong-state" => config.faults.wrong_state = true,
            "--wrong-iss" => config.faults.wrong_iss = true,
            "--access-denied" => config.faults.access_denied = true,
            "--http-500-token" => config.faults.http_500_token = true,
            "--malformed-token-json" => config.faults.malformed_token_json = true,
            "--expired-token" => config.faults.expired_token = true,
            _ => return Err(io::Error::other(format!("unknown fixture flag {flag}"))),
        }
    }
    let idp = TestIdp::listen(port, config)?;
    println!("{}", idp.issuer());
    loop {
        thread::park();
    }
}
