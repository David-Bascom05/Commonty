// git-lfs runs this for a commonty:// repository's large files (the helper
// sets lfs.standalonetransferagent): git-lfs's custom transfer protocol on
// stdin and stdout.
use std::process::ExitCode;

fn main() -> ExitCode {
    commonty_agent::mark();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match commonty_git::lfs::run(stdin.lock(), &mut stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("git-lfs-commonty: {e}");
            ExitCode::FAILURE
        }
    }
}
