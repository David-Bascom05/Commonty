// Git runs this for commonty:// addresses: `git-remote-commonty <remote> <url>`,
// talking the helper protocol on stdin and stdout.
use commonty_git::helper::Helper;
use std::process::ExitCode;

fn main() -> ExitCode {
    commonty_agent::mark();
    let args: Vec<String> = std::env::args().collect();
    let Some(url) = args.get(2).or(args.get(1)) else {
        eprintln!("git-remote-commonty is run by git: git clone commonty://<owner>/<repo>");
        return ExitCode::FAILURE;
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let r = Helper::open(url).and_then(|mut h| h.run(stdin.lock(), &mut stdout.lock()));
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty: {e}");
            ExitCode::FAILURE
        }
    }
}
