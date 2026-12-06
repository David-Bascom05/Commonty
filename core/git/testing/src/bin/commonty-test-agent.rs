// Tests only: an agent for a device whose keys are in files, for the tests
// that run stock git from outside Rust (the VM test, the app's walk).
//   commonty-test-agent serve <storage folder> <username> <address>
//                                     says "ready", then answers until its
//                                     standard input closes
//   commonty-test-agent owner <storage folder>
//                                     the owner's key, as boxes know it
use std::process::ExitCode;

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("serve") => {
            let [_, storage, username, address] = args else {
                return Err("serve <storage folder> <username> <address>".into());
            };
            let _agent = commonty_git_testing::TestAgent::start(storage.as_ref(), username, address.as_ref())?;
            println!("ready");
            // until whoever started it ends: its standard input closes
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            Ok(())
        }
        Some("owner") => {
            let storage = args.get(1).ok_or("owner <storage folder>")?;
            let c = commonty_git_testing::open(storage.as_ref())?;
            println!("{}", commonty_git::record::hex(&c.owner()));
            Ok(())
        }
        _ => Err("serve <storage folder> <username> <address> | owner <storage folder>".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-test-agent: {e}");
            ExitCode::FAILURE
        }
    }
}
