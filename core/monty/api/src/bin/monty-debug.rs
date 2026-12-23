//! `monty-debug [files+git+settings | large] [chip]`: print what the fixture
//! registry publishes in a space with everything on, or the state chip.

use commonty_monty_api::{debug, fixtures, Audience, SpaceView};

fn main() {
    let mut args = std::env::args().skip(1);
    let which = args.next().unwrap_or_else(|| "files+git+settings".into());
    let r = match which.as_str() {
        "files+git+settings" => fixtures::files_git_settings(),
        "large" => fixtures::large(40, 60),
        other => {
            eprintln!("unknown registry '{other}': files+git+settings or large");
            std::process::exit(2);
        }
    };
    match args.next().as_deref() {
        Some("chip") => {
            let s = fixtures::files_state()
                .normalize(
                    r.app("files").expect("fixture has files"),
                    &Default::default(),
                )
                .expect("fixture state is clean");
            print!("{}", debug::chip(&s, Audience::Decision));
        }
        _ => {
            let on = SpaceView::new(&["files", "git", "passwords"]);
            print!("{}", debug::registry(&r, &on));
        }
    }
}
