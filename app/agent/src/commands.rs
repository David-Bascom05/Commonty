//! Every command `commonty` has, in one table: the command takes no verb
//! that is not here and no option its row does not name, its help is
//! printed from here (tests/commands.rs), and the reference pages
//! (docs/guide/developers/cli) are written from here by tests/reference.rs.
//! So a command or an option cannot be added without its help and its page

/// What a command does to the account, as `Request` says (tests/commands.rs
/// holds the two together)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    Reads,
    Changes,
    /// a change the app asks about each time, below "Allow everything"
    Asks,
}

/// One option: `name` without its dashes, `value` as the help shows it
/// (empty: the option stands alone)
#[derive(Debug, Clone, Copy)]
pub struct Opt {
    pub name: &'static str,
    pub value: &'static str,
    pub about: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct Command {
    /// "git", "files", ...
    pub group: &'static str,
    /// its verb; empty for `queue`, whose first word is the repository
    pub verb: &'static str,
    /// what follows it, options too, as the help shows it
    pub usage: &'static str,
    /// a few words after the usage in the help
    pub note: &'static str,
    pub about: &'static str,
    pub opts: &'static [Opt],
    pub does: Does,
    /// what it prints
    pub prints: &'static str,
}

/// A group of commands: one page of the reference
#[derive(Debug, Clone, Copy)]
pub struct Group {
    pub name: &'static str,
    pub title: &'static str,
    /// the page's one line in lists and search
    pub description: &'static str,
    /// the page's opening words
    pub about: &'static str,
    /// its failures are JSON on standard error (`pr`, `issue`, `queue`)
    pub json: bool,
}

const fn flag(name: &'static str, about: &'static str) -> Opt {
    Opt { name, value: "", about }
}
const fn opt(name: &'static str, value: &'static str, about: &'static str) -> Opt {
    Opt { name, value, about }
}
const NOTHING: &str = "Nothing.";
const REPO_LINE: &str = "The repository in one line: `owner/name`, `public` or `private`, its description, then its topics in brackets.";
const JSON: &str = "The app's answer, as JSON.";

pub const GROUPS: &[Group] = &[
    Group {
        name: "git",
        title: "commonty git",
        description: "Repositories, runs, releases, packages, caches, secrets and actions from a terminal.",
        about: "Cloning, fetching and pushing are git's own commands. These do the rest: a repository's settings, its runs, releases, packages, caches, secrets and actions. They work on your own repositories, named `notes` or `ann/notes`.",
        json: false,
    },
    Group {
        name: "pr",
        title: "commonty pr",
        description: "Pull requests from a terminal, answered as JSON.",
        about: "Open, read, review and merge pull requests. Name your own repository `notes`; name another member's `bo/tool` to read it, comment and review. You merge and queue only in your own.",
        json: true,
    },
    Group {
        name: "issue",
        title: "commonty issue",
        description: "Issues from a terminal, answered as JSON.",
        about: "Open, read and change issues, in your own repositories (`notes`) and in other members' (`bo/tool`).",
        json: true,
    },
    Group {
        name: "queue",
        title: "commonty queue",
        description: "The merge queue from a terminal, answered as JSON.",
        about: "Turn a repository's merge queue on or off, and have it take its next step now.",
        json: true,
    },
    Group {
        name: "files",
        title: "commonty files",
        description: "List, get, put and delete files in Commonty from a terminal.",
        about: "Read and write the files in your Files. A name is a path without a leading slash, such as `reports/june.csv`; there are no folders to make first.",
        json: false,
    },
    Group {
        name: "mail",
        title: "commonty mail",
        description: "List, read and send mail from a terminal.",
        about: "Read your mail, and send plain text to other members.",
        json: false,
    },
    Group {
        name: "photos",
        title: "commonty photos",
        description: "Find, import, export and sort photos from a terminal.",
        about: "Work with your photo library. When you allow a program Photos, you also choose whether it may add photos, and whether it reaches the whole library or only some albums. Photos and albums are named by their ids, which `list` and `albums` print.",
        json: false,
    },
    Group {
        name: "computer",
        title: "commonty computer",
        description: "List your computers and open a shell on one.",
        about: "See your computers, and log in to one with your system's own ssh. Your key stays in the app, which signs each login.",
        json: false,
    },
];

pub const COMMANDS: &[Command] = &[
    // git
    Command { group: "git", verb: "list", usage: "", note: "", about: "Lists your repositories.", opts: &[], does: Does::Reads, prints: "One repository a line: `owner/name`, `public` or `private`, its description, then its topics in brackets." },
    Command { group: "git", verb: "public", usage: "<repo>", note: "", about: "Makes a repository public: anyone can read it.", opts: &[], does: Does::Asks, prints: REPO_LINE },
    Command {
        group: "git", verb: "private", usage: "<repo> [--lose-missing]", note: "",
        about: "Makes a repository private again.",
        opts: &[flag("lose-missing", "Go on even if no box gives back some of its Git LFS objects. Those are lost for good, so the app asks first.")],
        does: Does::Changes, prints: REPO_LINE,
    },
    Command {
        group: "git", verb: "describe", usage: "<repo> [--description <text>] [--topics a,b] [--default-branch <branch>]", note: "",
        about: "Changes a repository's description, topics or default branch. What you leave out stays.",
        opts: &[
            opt("description", "<text>", "Its description."),
            opt("topics", "a,b", "Its topics, separated by commas. They replace the ones it has."),
            opt("default-branch", "<branch>", "The branch a clone checks out."),
        ],
        does: Does::Changes, prints: REPO_LINE,
    },
    Command {
        group: "git", verb: "delete", usage: "<repo>", note: "", about: "Deletes a repository.", opts: &[], does: Does::Asks,
        prints: "Nothing, or how many boxes have not answered yet. Each removes it when it does.",
    },
    Command {
        group: "git", verb: "runs", usage: "<repo>", note: "", about: "Lists a repository's workflow runs, newest first.", opts: &[], does: Does::Reads,
        prints: "For each run its id, conclusion, workflow and job, then a line for each output with its size in bytes and name.",
    },
    Command {
        group: "git", verb: "checks", usage: "<repo> <commit>", note: "", about: "Shows one commit's checks, and whether each check its branch requires passes. Name the commit by all 40 digits.",
        opts: &[], does: Does::Reads,
        prints: "One check a line: conclusion, workflow, job, run, attempt and runner. Then `required check <name>: passes` or `does not pass`.",
    },
    Command {
        group: "git", verb: "rerun", usage: "<repo> <commit> [--all]", note: "",
        about: "Runs a commit's workflows once more: what did not pass, and the jobs those need. Name the commit by all 40 digits. A branch, a tag or an open pull request must be at it, and no run of it still going.",
        opts: &[flag("all", "Run every job again, also those that passed.")], does: Does::Changes,
        prints: "JSON: `queued`, how many jobs were queued now, and `pulls`, the pull requests whose jobs come with the next pass over them.",
    },
    Command {
        group: "git", verb: "wait", usage: "[--since <at>] [--seconds <1-600>]", note: "",
        about: "Waits until something in Git or CI changes, instead of asking again and again. Without `--since` it answers at once.",
        opts: &[
            opt("since", "<at>", "The `at` of the answer before: ends when something has changed since."),
            opt("seconds", "<1-600>", "How long to wait at most. 60, unless you say."),
        ],
        does: Does::Reads, prints: "JSON: `at`, to wait on next, and `changed`. It says that something changed, not what.",
    },
    Command {
        group: "git", verb: "run-output", usage: "<repo> <run> [<output>]", note: "(the log, unless named; to standard output)",
        about: "Prints one output of a run. Without a name, it is the log.", opts: &[], does: Does::Reads, prints: "The output's bytes.",
    },
    Command { group: "git", verb: "run-delete", usage: "<repo> <run>", note: "", about: "Deletes a run with its log and artifacts.", opts: &[], does: Does::Asks, prints: NOTHING },
    Command {
        group: "git", verb: "releases", usage: "<repo>", note: "", about: "Lists a repository's releases, newest first.", opts: &[], does: Does::Reads,
        prints: "For each release its tag, date (UTC), name, and `draft` or `prerelease`, then a line for each file with its size in bytes and name.",
    },
    Command {
        group: "git", verb: "release", usage: "<repo> <tag> [--name <text>] [--notes <text>] [--draft] [--prerelease] [<file>...]", note: "",
        about: "Publishes a release on a tag you have pushed, with its files. A release has at most 1,000 files, each at most 5 GB.",
        opts: &[
            opt("name", "<text>", "Its name. The tag, unless you say."),
            opt("notes", "<text>", "Its notes."),
            flag("draft", "Mark it a draft."),
            flag("prerelease", "Mark it a prerelease."),
        ],
        does: Does::Changes, prints: NOTHING,
    },
    Command {
        group: "git", verb: "release-download", usage: "<repo> <tag> <file> [<to> | -]", note: "", about: "Saves one file of a release: under its own name, at `<to>`, or to standard output with `-`. A file already there is replaced.",
        opts: &[], does: Does::Reads, prints: "Nothing, or the file's bytes with `-`.",
    },
    Command { group: "git", verb: "release-delete", usage: "<repo> <tag>", note: "", about: "Deletes a release and its files. The tag stays.", opts: &[], does: Does::Asks, prints: NOTHING },
    Command {
        group: "git", verb: "packages", usage: "<repo>", note: "", about: "Lists a repository's packages, every version, newest first.", opts: &[], does: Does::Reads,
        prints: "For each version its kind, name, version and date (UTC), then a line for each file with its size in bytes and name.",
    },
    Command {
        group: "git", verb: "package-publish", usage: "<repo> <npm | pypi | cargo | oci> <file> [--name <image>] [--tag <tag>]", note: "",
        about: "Publishes a package file: npm's tarball, a wheel or source archive, a `.crate`, or an OCI image layout's tar. Its name and version are read from the file. A file is at most 5 GB.",
        opts: &[opt("name", "<image>", "An image's name."), opt("tag", "<tag>", "An image's tag.")],
        does: Does::Changes, prints: "The kind, name and version published.",
    },
    Command {
        group: "git", verb: "package-download", usage: "<repo> <kind> <name> <version> <file> [<to> | -]", note: "",
        about: "Saves one file of a package version: under its own name, at `<to>`, or to standard output with `-`. A file already there is replaced.",
        opts: &[], does: Does::Reads, prints: "Nothing, or the file's bytes with `-`.",
    },
    Command { group: "git", verb: "package-delete", usage: "<repo> <kind> <name> <version>", note: "", about: "Deletes one version of a package, with its files.", opts: &[], does: Does::Asks, prints: NOTHING },
    Command {
        group: "git", verb: "caches", usage: "<repo>", note: "", about: "Lists the caches its workflows saved, newest first.", opts: &[], does: Does::Reads,
        prints: "One cache a line: size in bytes, date (UTC), scope and key.",
    },
    Command {
        group: "git", verb: "cache-delete", usage: "<repo> [<key>]", note: "(every cache when no key is named)", about: "Deletes the caches of one key. Without a key, it deletes every cache.",
        opts: &[], does: Does::Asks, prints: NOTHING,
    },
    Command {
        group: "git", verb: "secrets", usage: "<repo>", note: "(their names, never their values)", about: "Lists the names of its workflow secrets. Nothing reads a value back.",
        opts: &[], does: Does::Reads, prints: "One secret a line, with its name.",
    },
    Command {
        group: "git", verb: "secret-set", usage: "<repo> <NAME> [--branches <a,b>] [--workflows <x.yml,y.yml>]", note: "(the value on stdin)",
        about: "Sets a secret for its workflows. The value is read from standard input, so it is not in your shell's history. One line end at the end is dropped. A repository holds at most 100 secrets.",
        opts: &[
            opt("branches", "<a,b>", "Only runs of these branches get it."),
            opt("workflows", "<x.yml,y.yml>", "Only these workflow files get it."),
        ],
        does: Does::Asks, prints: NOTHING,
    },
    Command { group: "git", verb: "secret-delete", usage: "<repo> <NAME>", note: "", about: "Deletes a secret.", opts: &[], does: Does::Asks, prints: NOTHING },
    Command {
        group: "git", verb: "on-failure", usage: "<repo> [finish|stop|default]", note: "(what a failed job does to the others)",
        about: "Shows, or sets, what a failed job does to a run's other jobs: `finish` lets them go on, `stop` stops them, `default` goes back to Commonty's choice.",
        opts: &[], does: Does::Changes, prints: "The choice now: `finish`, `stop` or `default`.",
    },
    Command {
        group: "git", verb: "actions", usage: "<repo>", note: "(the actions its workflows use, pinned)", about: "Lists the actions its workflows use, each pinned to a commit.", opts: &[], does: Does::Reads,
        prints: "One action a line: its `uses:`, the commit, the repository its code comes from, and where in it.",
    },
    Command {
        group: "git", verb: "action-updates", usage: "<repo>", note: "", about: "Lists the pinned actions whose tag or branch names another commit now. It changes nothing.", opts: &[], does: Does::Reads,
        prints: "One action a line: its `uses:`, then the pinned commit `->` the new one.",
    },
    Command {
        group: "git", verb: "action-update", usage: "<repo> <owner/repo@ref> <commit>", note: "(asked in the app first)", about: "Moves an action's pin to a commit `action-updates` named.", opts: &[], does: Does::Asks,
        prints: "The pin as it is now, as `actions` prints it.",
    },
    Command {
        group: "git", verb: "action-add", usage: "<repo> <owner/repo@ref>", note: "", about: "Pins an action before a workflow uses it. One from GitHub is first copied into a public repository of yours.", opts: &[], does: Does::Asks,
        prints: "The pin, as `actions` prints it.",
    },
    // pull requests
    Command {
        group: "pr", verb: "list", usage: "<repo> [--state open|closed] [--search <text>] [--label <name>] [--author <name>]", note: "", about: "Lists pull requests, newest first.",
        opts: &[
            opt("state", "open|closed", "Which ones. Open, unless you say."),
            opt("search", "<text>", "Only those with this in the title, in capitals or not."),
            opt("label", "<name>", "Only those with this label."),
            opt("author", "<name>", "Only those by this member."),
        ],
        does: Does::Reads, prints: "JSON: how many are `open` and `closed`, and the `items`.",
    },
    Command { group: "pr", verb: "view", usage: "<repo> <number>", note: "", about: "Shows one pull request with its comments and reviews.", opts: &[], does: Does::Reads, prints: JSON },
    Command {
        group: "pr", verb: "create", usage: "<repo> --title <text> --head <branch> [--base <branch>] [--body <text>] [--draft]", note: "", about: "Opens a pull request in your own repository, from a branch you have pushed.",
        opts: &[
            opt("title", "<text>", "Its title. Needed."),
            opt("head", "<branch>", "The branch with the changes. Needed."),
            opt("base", "<branch>", "The branch to merge into. `main`, unless you say."),
            opt("body", "<text>", "Its text."),
            flag("draft", "Open it as a draft."),
        ],
        does: Does::Changes, prints: JSON,
    },
    Command {
        group: "pr", verb: "comment", usage: "<repo> <number> --body <text> [--path <file> --line <n> [--start <n>] [--old] | --reply <comment id>]", note: "",
        about: "Comments on a pull request: on the whole of it, on lines of a file, or in reply to a comment on lines.",
        opts: &[
            opt("body", "<text>", "The comment. Needed."),
            opt("path", "<file>", "The file, for a comment on its lines."),
            opt("line", "<n>", "The line, or the last of several."),
            opt("start", "<n>", "The first of several lines."),
            flag("old", "The line's number is in the file as it was before the change."),
            opt("reply", "<comment id>", "Answer this comment on lines."),
        ],
        does: Does::Changes, prints: JSON,
    },
    Command { group: "pr", verb: "resolve", usage: "<repo> <number> <comment id>", note: "", about: "Marks a comment on lines resolved.", opts: &[], does: Does::Changes, prints: JSON },
    Command { group: "pr", verb: "diff", usage: "<repo> <number>", note: "", about: "Shows what a pull request in your own repository changes, as git prints it. At most 4 MB: `truncated` says when there was more.", opts: &[], does: Does::Reads, prints: JSON },
    Command {
        group: "pr", verb: "review", usage: "<repo> <number> approve | changes | comment [--body <text>]", note: "", about: "Reviews another member's pull request: approve it, ask for changes, or only comment. You can't review your own.",
        opts: &[opt("body", "<text>", "The review's text.")], does: Does::Changes, prints: JSON,
    },
    Command {
        group: "pr", verb: "edit", usage: "<repo> <number> [--title <text>] [--body <text>] [--add-label <name>] [--remove-label <name>] [--state open|done|notPlanned]", note: "",
        about: "Changes a pull request. Give at least one option.",
        opts: &[
            opt("title", "<text>", "Its new title."),
            opt("body", "<text>", "Its new text."),
            opt("add-label", "<name>", "Add this label."),
            opt("remove-label", "<name>", "Take this label off."),
            opt("state", "open|done|notPlanned", "Close it (`done` or `notPlanned`), or open it again."),
        ],
        does: Does::Changes, prints: "JSON: the app's answer to each change, one a line.",
    },
    Command {
        group: "pr", verb: "merge", usage: "<repo> <number> [--method merge|squash|rebase]", note: "(asked in the app)", about: "Merges a pull request, if the branch's rules allow it.",
        opts: &[opt("method", "merge|squash|rebase", "How. `merge`, unless you say.")], does: Does::Asks, prints: JSON,
    },
    Command { group: "pr", verb: "queue", usage: "<repo> <number>", note: "(asked in the app)", about: "Puts a pull request in the merge queue.", opts: &[], does: Does::Asks, prints: JSON },
    Command { group: "pr", verb: "unqueue", usage: "<repo> <number>", note: "", about: "Takes a pull request out of the merge queue.", opts: &[], does: Does::Changes, prints: JSON },
    // issues
    Command {
        group: "issue", verb: "list", usage: "<repo> [--state open|closed] [--search <text>] [--label <name>] [--author <name>]", note: "", about: "Lists issues, newest first.",
        opts: &[
            opt("state", "open|closed", "Which ones. Open, unless you say."),
            opt("search", "<text>", "Only those with this in the title, in capitals or not."),
            opt("label", "<name>", "Only those with this label."),
            opt("author", "<name>", "Only those by this member."),
        ],
        does: Does::Reads, prints: "JSON: how many are `open` and `closed`, and the `items`.",
    },
    Command { group: "issue", verb: "view", usage: "<repo> <number>", note: "", about: "Shows one issue with its comments.", opts: &[], does: Does::Reads, prints: JSON },
    Command {
        group: "issue", verb: "create", usage: "<repo> --title <text> [--body <text>]", note: "", about: "Opens an issue.",
        opts: &[opt("title", "<text>", "Its title. Needed."), opt("body", "<text>", "Its text.")], does: Does::Changes, prints: JSON,
    },
    Command {
        group: "issue", verb: "comment", usage: "<repo> <number> --body <text>", note: "", about: "Comments on an issue.", opts: &[opt("body", "<text>", "The comment. Needed.")], does: Does::Changes, prints: JSON,
    },
    Command {
        group: "issue", verb: "edit", usage: "<repo> <number> [--title <text>] [--body <text>] [--add-label <name>] [--remove-label <name>] [--state open|done|notPlanned]", note: "",
        about: "Changes an issue. Give at least one option.",
        opts: &[
            opt("title", "<text>", "Its new title."),
            opt("body", "<text>", "Its new text."),
            opt("add-label", "<name>", "Add this label."),
            opt("remove-label", "<name>", "Take this label off."),
            opt("state", "open|done|notPlanned", "Close it (`done` or `notPlanned`), or open it again."),
        ],
        does: Does::Changes, prints: "JSON: the app's answer to each change, one a line.",
    },
    // the merge queue
    Command {
        group: "queue", verb: "", usage: "<repo> [run | on --checks a,b [--depth <n>] | off]", note: "(on and off: asked in the app)",
        about: "`run`, or nothing, has the queue take its next step now. `on` turns the queue on, or changes it. `off` turns it off.",
        opts: &[
            opt("checks", "a,b", "The checks a queued pull request must pass, separated by commas. Needed with `on`."),
            opt("depth", "<n>", "How many pull requests it tests at once. 1, unless you say."),
        ],
        does: Does::Changes, prints: JSON,
    },
    // files
    Command {
        group: "files", verb: "list", usage: "[<folder>]", note: "", about: "Lists your files, or only those whose name starts with `<folder>`. End it with a slash to name one folder and no other.", opts: &[], does: Does::Reads,
        prints: "One file a line: size in bytes, date (UTC) and name.",
    },
    Command {
        group: "files", verb: "get", usage: "<name> [<file> | -] [--force]", note: "(never over a file unless --force)", about: "Saves a file from Commonty: under its own name here, as `<file>`, or to standard output with `-`.", opts: &[flag("force", "Replace a file already there.")], does: Does::Reads,
        prints: "Nothing, or the file's bytes with `-`.",
    },
    Command {
        group: "files", verb: "put", usage: "<file> [<name>]", note: "", about: "Puts a file into Commonty, under its own name or as `<name>`. One already there is replaced. A file is at most 4 GiB.", opts: &[], does: Does::Changes, prints: NOTHING,
    },
    Command { group: "files", verb: "delete", usage: "<name> [--dry-run]", note: "", about: "Deletes a file.", opts: &[flag("dry-run", "Say what it would delete, and delete nothing.")], does: Does::Asks, prints: "Nothing. With `--dry-run`, the file it would delete and its size in bytes." },
    // mail
    Command {
        group: "mail", verb: "list", usage: "[--unread] [--sent] [--spam] [--label <label>] [--search <text>] [--limit <n>]", note: "", about: "Lists your mail, newest first.",
        opts: &[
            flag("unread", "Only what you have not read."),
            flag("sent", "What you sent."),
            flag("spam", "What is in Spam."),
            opt("label", "<label>", "Only mail with this label."),
            opt("search", "<text>", "Only mail with these words."),
            opt("limit", "<n>", "At most this many."),
        ],
        does: Does::Reads, prints: "One message a line: `*` when unread, its id, date (UTC), who it is from, and its subject.",
    },
    Command { group: "mail", verb: "read", usage: "<id>", note: "", about: "Shows one message.", opts: &[], does: Does::Reads, prints: "Who it is from and to, its date and subject, then its text, then the name of each attached file." },
    Command {
        group: "mail", verb: "send", usage: "--to <member> --subject <subject> [--confirm <username>]", note: "(the text on standard input)", about: "Sends plain text to another member. The text is read from standard input, at most 200 KB.",
        opts: &[
            opt("to", "<member>", "Who it is to. Needed."),
            opt("subject", "<subject>", "Its subject. Needed."),
            opt("confirm", "<username>", "When `--to` is an alias: the member it reaches. Without it the command names that member and sends nothing."),
        ],
        does: Does::Asks, prints: NOTHING,
    },
    // photos
    Command {
        group: "photos", verb: "list", usage: "[--album <id>] [--from <date>] [--to <date>] [--search <text>] [--photos | --videos] [--favourites] [--limit <n>]", note: "", about: "Lists photos and videos, newest first.",
        opts: &[
            opt("album", "<id>", "Only this album."),
            opt("from", "<date>", "Taken on this day or later, as YYYY-MM-DD."),
            opt("to", "<date>", "Taken on this day or before, as YYYY-MM-DD."),
            opt("search", "<text>", "Only those with these words in their details."),
            flag("photos", "Only photos."),
            flag("videos", "Only videos."),
            flag("favourites", "Only favourites."),
            opt("limit", "<n>", "At most this many. 100, unless you say."),
        ],
        does: Does::Reads, prints: "One a line: its id, when it was taken, `photo` or `video`, and its name. `(more: narrow it, or raise --limit)` on standard error when there are more.",
    },
    Command {
        group: "photos", verb: "get", usage: "<id> [<file> | -] [--edited | --screen | --grid] [--force]", note: "(never over a file unless --force)", about: "Saves one photo: its original, under its own name, as `<file>`, or to standard output with `-`.",
        opts: &[
            flag("edited", "As you edited it."),
            flag("screen", "A picture the size of a screen."),
            flag("grid", "The small picture the grid shows."),
            flag("force", "Replace a file already there."),
        ],
        does: Does::Reads, prints: "Nothing, or the photo's bytes with `-`.",
    },
    Command {
        group: "photos", verb: "import", usage: "<file or folder>... [--album <id>]", note: "(Google Takeout's details beside a file are read)", about: "Adds photos and videos, and every one in the folders you name. One already in your library is not added again. Dates, places and captions are read from the files Google Takeout puts beside each photo.",
        opts: &[opt("album", "<id>", "Put them in this album too.")], does: Does::Changes, prints: "How many were added and how many were already there. A file that failed is named on standard error, and the command then ends with 1.",
    },
    Command {
        group: "photos", verb: "export", usage: "<folder> [--album <id>] [--from <date>] [--to <date>] [--search <text>] [--all] [--edited]", note: "", about: "Saves many photos into a folder, which it makes. A name already taken gets a number, so nothing is replaced.",
        opts: &[
            opt("album", "<id>", "This album."),
            opt("from", "<date>", "Taken on this day or later, as YYYY-MM-DD."),
            opt("to", "<date>", "Taken on this day or before, as YYYY-MM-DD."),
            opt("search", "<text>", "Those with these words in their details."),
            flag("all", "The whole library. The app asks first."),
            flag("edited", "As you edited them, not the originals."),
        ],
        does: Does::Reads, prints: "How many were exported, and where to.",
    },
    Command { group: "photos", verb: "albums", usage: "", note: "", about: "Lists your albums.", opts: &[], does: Does::Reads, prints: "One album a line: its id, how many photos it has, and its name." },
    Command { group: "photos", verb: "album-add", usage: "<album> <id>...", note: "", about: "Puts photos in an album, at most 1,000 at a time.", opts: &[], does: Does::Changes, prints: NOTHING },
    Command { group: "photos", verb: "album-remove", usage: "<album> <id>...", note: "", about: "Takes photos out of an album. They stay in your library.", opts: &[], does: Does::Changes, prints: NOTHING },
    Command { group: "photos", verb: "trash", usage: "<id>...", note: "(asked in the app first)", about: "Moves photos to Trash, at most 1,000 at a time.", opts: &[], does: Does::Asks, prints: "How many were moved." },
    // computers
    Command { group: "computer", verb: "list", usage: "", note: "", about: "Lists your computers.", opts: &[], does: Does::Reads, prints: "One computer a line: its name, its state, and the login and address, as `user@address`." },
    Command {
        group: "computer", verb: "ssh", usage: "<name> [<command>...]", note: "(your system's ssh, with this device's key in the app)", about: "Opens a shell on a computer, or runs one command there. What follows the name goes to ssh as it is. Not on Windows yet.",
        opts: &[], does: Does::Changes, prints: "What ssh prints. It ends with ssh's exit code.",
    },
    Command {
        group: "computer", verb: "connect", usage: "<name>", note: "(for ssh's ProxyCommand)", about: "Carries standard input and output to a computer's SSH port. `ssh` runs it for you when this device is not on your computers' network.",
        opts: &[], does: Does::Changes, prints: "What the computer's SSH server sends.",
    },
];

/// The command of these words, or none
pub fn find(group: &str, verb: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.group == group && (c.verb == verb || c.verb.is_empty()))
}

impl Command {
    /// Its option of this name, or none
    pub fn opt(&self, name: &str) -> Option<&'static Opt> {
        self.opts.iter().find(|o| o.name == name)
    }

    /// Its own help: the line, what it does, its options, what it prints
    pub fn help(&self) -> String {
        let mut s = if self.note.is_empty() { self.line() } else { format!("{}   {}", self.line(), self.note) };
        s += &format!("\n\n{}\n", self.about);
        for o in self.opts {
            let shown = if o.value.is_empty() { format!("--{}", o.name) } else { format!("--{} {}", o.name, o.value) };
            s += &format!("\n  {shown}: {}", o.about);
        }
        s + &format!("{}Prints: {}", if self.opts.is_empty() { "\n" } else { "\n\n" }, self.prints)
    }

    /// "commonty git delete <repo>"
    pub fn line(&self) -> String {
        ["commonty", self.group, self.verb, self.usage].iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }
}

/// The help of these groups, one command a line
pub fn help(groups: &[&str]) -> String {
    let lines: Vec<String> = COMMANDS
        .iter()
        .filter(|c| groups.contains(&c.group))
        .map(|c| if c.note.is_empty() { c.line() } else { format!("{}   {}", c.line(), c.note) })
        .collect();
    lines.join("\n")
}

/// `commonty`'s own help
pub fn usage() -> String {
    format!(
        "{}\ncommonty pr | issue | queue ...   (issues, pull requests and the merge queue, as JSON)\n{}\n  dates are YYYY-MM-DD",
        help(&["git"]),
        help(&["files", "mail", "photos", "computer"])
    )
}

/// A group's page of the reference, `order`ed in the CLI's section
pub fn page(g: &Group, order: usize) -> String {
    let mut s = format!(
        "---\ntitle: {}\nsection: Command line\norder: {order}\ndescription: {}\n---\n\n{}\n\n",
        g.title, g.description, g.about
    );
    s += "This page is written from the command itself. [Examples](examples.md) shows these commands at work.\n";
    for c in COMMANDS.iter().filter(|c| c.group == g.name) {
        let name = if c.verb.is_empty() { c.group.to_string() } else { format!("{} {}", c.group, c.verb) };
        s += &format!("\n## {name}\n\n```text\n{}\n```\n\n{}\n", c.line(), c.about);
        if !c.opts.is_empty() {
            s += "\n";
            for o in c.opts {
                let shown = if o.value.is_empty() { format!("--{}", o.name) } else { format!("--{} {}", o.name, o.value) };
                s += &format!("- `{shown}`: {}\n", o.about);
            }
        }
        s += &format!("\n**Prints:** {}\n", c.prints);
        s += match (c.does, c.group) {
            (_, "queue") => "\n**Asks first:** `on` and `off`, every time. `run` changes things too, but does not ask.\n",
            (Does::Reads, _) => "\n**Changes nothing.**\n",
            (Does::Changes, _) => "\n**Makes a change.** A program you allowed only to read is refused.\n",
            (Does::Asks, _) => "\n**Asks first.** The app asks you every time, unless you chose \"Allow everything\" for this program.\n",
        };
    }
    s += "\n## Exit codes\n\n- `0`: done.\n";
    s += if g.json {
        "- `1`: not done. Standard error has one line of JSON, `{\"error\":{\"code\":…,\"message\":…}}`. The `code` is `locked`, `denied`, `not_found`, `refused` or `failed`; [Exit codes and errors](errors.md) says what each means.\n- `3`: Git is off for programs, or its app is off. The JSON is the same.\n"
    } else {
        "- `1`: not done. Standard error says why, after `commonty:`.\n- `3`: this service is off for programs, or its app is off. The message names the setting.\n"
    };
    if g.name == "computer" {
        s += "- `computer ssh` ends with ssh's own code: the remote command's, or 255 when ssh could not connect.\n";
    }
    s
}
