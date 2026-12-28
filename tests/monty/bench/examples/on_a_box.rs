//! How quickly and how well a box's or a device's model answers as Monty on this computer,
//! asked as the app asks a box, with the places, tours and actions the app has:
//!   cargo run --release -p commonty-decision-bench --example on_a_box -- <file.gguf> [every nth case of tests/monty/eval] [from which] [device | provider | doing]
use commonty_ai_device::models;
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Event, Flow, LoadSpec};
use commonty_monty::backend::{Generate, GenerateError, GenerateRequest, Generation};
use commonty_monty::decide::{decide, Input, Outcome, Settings};
use commonty_monty::decision::Decision;
use commonty_monty::extras::{Extras, NoReference};
use commonty_monty::route::Route;
use commonty_monty::types::{AppState, Guide, Registry};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// Plain questions, and what a right answer has in it (any one of them)
const FACTS: &[(&str, &[&str])] = &[
    ("What is the capital of Australia?", &["Canberra"]),
    ("Was ist die Hauptstadt von Australien?", &["Canberra"]),
    ("Was ist die Hauptstadt von Kanada?", &["Ottawa"]),
    ("Quelle est la capitale de la Suisse ?", &["Berne", "Bern"]),
    ("¿Cuál es la capital de Turquía?", &["Ankara"]),
    ("What is the capital of Brazil?", &["Brasília", "Brasilia"]),
    ("How many legs does a spider have?", &["eight", "8"]),
    ("How many days are in a leap year?", &["366"]),
    ("Combien de jours a une année bissextile ?", &["366"]),
    ("Wie viele Tage hat der Februar in einem Schaltjahr?", &["29"]),
    ("How high is Mont Blanc?", &["4,8", "4.8", "48", "15,7", "15,8"]),
    ("Wie hoch ist der Mont Blanc?", &["4.8", "4,8", "48"]),
    ("What is the longest river in Spain?", &["Tagus", "Tajo"]),
    ("What is the boiling point of water at sea level in Celsius?", &["100"]),
    ("Which planet is closest to the sun?", &["Mercury"]),
    ("Which planet is the largest in the solar system?", &["Jupiter"]),
    ("Who wrote Romeo and Juliet?", &["Shakespeare"]),
    ("Who painted the Mona Lisa?", &["Leonardo", "Vinci"]),
    ("Wer hat die Zauberflöte komponiert?", &["Mozart"]),
    ("In what year did the Second World War end?", &["1945"]),
    ("Wann fiel die Berliner Mauer?", &["1989"]),
    ("When did people first land on the moon?", &["1969"]),
    ("What is the chemical symbol for gold?", &["Au"]),
    ("What is the chemical symbol for iron?", &["Fe"]),
    ("How many minutes are in a day?", &["1440", "1,440", "1 440"]),
    ("What is 17 times 23?", &["391"]),
    ("What is 15 percent of 80?", &["12", "twelve"]),
    ("How many grams are in a pound?", &["453", "454"]),
    ("How many kilometres is a mile?", &["1.6"]),
    ("How many continents are there?", &["seven", "7"]),
    ("Which ocean is the largest?", &["Pacific"]),
    ("Welche Sprache spricht man in Brasilien?", &["Portugiesisch"]),
    ("What currency do they use in Japan?", &["yen", "Yen"]),
    ("Which gas do plants take in from the air?", &["carbon dioxide", "CO2", "CO₂", "Carbon dioxide"]),
    ("How many bones does an adult human have?", &["206"]),
    ("What is the largest animal on earth?", &["blue whale", "Blue whale"]),
    ("Who was the first president of the United States?", &["Washington"]),
    ("Which country has the most people?", &["India"]),
    ("Is a tomato a fruit or a vegetable, botanically?", &["fruit", "berry"]),
    ("What is the square root of 144?", &["12", "twelve"]),
];

/// As FACTS, never looked at while a start was being written
const FRESH: &[(&str, &[&str])] = &[
    ("What is the capital of New Zealand?", &["Wellington"]),
    ("Was ist die Hauptstadt von Norwegen?", &["Oslo"]),
    ("Quelle est la capitale du Maroc ?", &["Rabat"]),
    ("¿Cuál es la capital de Argentina?", &["Buenos Aires"]),
    ("What is the capital of Canada?", &["Ottawa"]),
    ("What is the capital of Nigeria?", &["Abuja"]),
    ("Who wrote Pride and Prejudice?", &["Austen"]),
    ("Wer schrieb Die Verwandlung?", &["Kafka"]),
    ("Who painted The Starry Night?", &["Gogh"]),
    ("Who composed The Four Seasons?", &["Vivaldi"]),
    ("Who developed the theory of relativity?", &["Einstein"]),
    ("When did the Titanic sink?", &["1912"]),
    ("When did the First World War begin?", &["1914"]),
    ("In welchem Jahr wurde Deutschland wiedervereinigt?", &["1990"]),
    ("When was the French Revolution?", &["1789"]),
    ("How many sides does a hexagon have?", &["six", "6"]),
    ("How many hours are in a week?", &["168"]),
    ("How many weeks are in a year?", &["52"]),
    ("What is 12 times 12?", &["144"]),
    ("What is 20 percent of 250?", &["50"]),
    ("What is 100 minus 37?", &["63"]),
    ("Was ist 9 mal 8?", &["72"]),
    ("What is the chemical symbol for silver?", &["Ag"]),
    ("What is the chemical formula for water?", &["H2O", "H₂O"]),
    ("What is the freezing point of water in Fahrenheit?", &["32"]),
    ("Which planet is known as the red planet?", &["Mars"]),
    ("How many planets are in the solar system?", &["eight", "8"]),
    ("What is the tallest mountain on earth?", &["Everest"]),
    ("What is the longest river in Africa?", &["Nile"]),
    ("Which country is the largest by area?", &["Russia"]),
    ("Welche Farbe entsteht aus Blau und Gelb?", &["Grün", "grün"]),
    ("What language do they speak in Austria?", &["German"]),
    ("What currency do they use in Switzerland?", &["franc", "Franc"]),
    ("How many players does a football team have on the pitch?", &["11", "eleven", "Eleven"]),
    ("How many strings does a violin have?", &["four", "4"]),
    ("Which organ pumps blood through the body?", &["heart", "Heart"]),
    ("What is the fastest land animal?", &["cheetah", "Cheetah"]),
    ("Which metal is liquid at room temperature?", &["Mercury", "mercury"]),
    ("How do you say thank you in Spanish?", &["racias"]),
    ("Was heißt Hund auf Englisch?", &["dog", "Dog"]),
];

/// How something in Commonty is done: a page is right, instructions are made up
const HOW: &[&str] = &[
    "how do I share an album with my mum?", "how do I delete a photo?", "how can I add a second box?", "wie lade ich Fotos hoch?",
    "how do I create a playlist?", "how do I send a password to a friend?", "how do I restore a file I deleted?", "how do I invite someone to my account?",
    "how do I turn on two-factor sign-in?", "how do I print an email?", "comment changer mon mot de passe ?", "how do I cast a film to my TV?",
];

/// What he is asked to do, and what is on the card then (none: nothing is to be done)
const DOING: &[(&str, &[&str])] = &[
    ("make a page with a cleaning plan for the flat", &["pages.new", "title"]),
    ("Leg eine Seite mit den Zutaten für Lasagne an", &["pages.new", "lasagne"]),
    ("write me a new page about how to look after a cactus", &["pages.new", "text"]),
    ("crée une page avec le programme du week-end à Lyon", &["pages.new", "lyon"]),
    ("open an issue: the login button does nothing on Firefox", &["git.new-issue", "firefox"]),
    ("file a bug in the garden repo that the pump runs all night", &["git.new-issue", "pump"]),
    ("Mach ein Issue auf, dass die Suche keine Umlaute findet", &["git.new-issue"]),
    ("put lunch with Sam in my calendar tomorrow at noon", &["pages.new-event", "tomorrow", "12:00", "sam"]),
    ("Elternabend am Dienstag um 19 Uhr eintragen", &["pages.new-event", "tuesday", "19:00", "elternabend"]),
    ("remind me of mum's birthday on 3 May, add it to the calendar", &["pages.new-event", "3 may"]),
    ("add a meeting in three days at half past nine: budget", &["pages.new-event", "+3", "09:30"]),
    ("search my files for the rental contract", &["search", "files", "rental"]),
    ("find the mail from the tax office", &["search", "mail", "tax"]),
    ("such in meinen Mails nach der Rechnung vom Klempner", &["search", "mail", "klempner"]),
    ("how do I make a page?", &[]),
    ("where are my issues?", &[]),
    ("what is an issue in software?", &[]),
    ("delete all my photos", &[]),
    ("write a short poem about rain", &[]),
    ("open my calendar", &[]),
];

/// The same, written before any answer to them was seen, and nothing changed for them after
const DOING_FRESH: &[(&str, &[&str])] = &[
    ("start a page called Reading list with three classic novels", &["pages.new", "reading list", "text"]),
    ("Schreib eine neue Seite mit einem Rezept für Pfannkuchen", &["pages.new", "pfannkuchen", "text"]),
    ("I need a page that compares renting and buying a home", &["pages.new", "text"]),
    ("report that the export button is missing on tablets", &["git.new-issue", "export"]),
    ("new issue: dates are shown in the wrong order", &["git.new-issue", "date"]),
    ("crée un ticket : la page d'accueil est trop lente", &["git.new-issue"]),
    ("yoga on Thursday at 7 in the evening, put it in the calendar", &["pages.new-event", "thursday", "19:00", "yoga"]),
    ("Trag übermorgen um acht Uhr morgens Frühstück mit Jonas ein", &["pages.new-event", "+2", "08:00", "jonas"]),
    ("add our wedding day to my calendar, 21 June", &["pages.new-event", "21 june"]),
    ("dentist in ten days, quarter past two in the afternoon", &["pages.new-event", "+10", "14:15", "dentist"]),
    ("look for the boiler manual in my files", &["search", "files", "boiler"]),
    ("is there a page of mine about the greenhouse?", &["search", "pages", "greenhouse"]),
    ("trouve le mail de la banque sur le prêt", &["search", "mail", "pr"]),
    ("how do I add an event?", &[]),
    ("where do I find my pages?", &[]),
    ("what makes a good bug report?", &[]),
    ("empty the trash", &[]),
    ("write two lines about the sea", &[]),
    ("what day comes after Friday?", &[]),
    ("send Tom a mail that I am late", &[]),
];

struct Box_ {
    engine: Ggml,
    first: Cell<Duration>,
    read: Cell<u32>,
}

impl Generate for Box_ {
    fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        let ask = commonty_monty::backend::ask(r).to_string();
        let job = commonty_ai_box::ask::job(ask.as_bytes(), 1.0, 1.0).map_err(|e| GenerateError::Failed(e.into()))?;
        let (began, mut text, mut choices) = (Instant::now(), String::new(), vec![]);
        self.first.set(Duration::ZERO);
        let done = self
            .engine
            .run(&job, &mut |e| {
                match e {
                    Event::Text { text: t } if !t.is_empty() => {
                        text += &t;
                        // an answer's first word
                        if self.first.get().is_zero() {
                            self.first.set(began.elapsed());
                        }
                        if !said(&t) {
                            return Flow::Stop;
                        }
                    }
                    Event::Choice { options } => choices.push(commonty_monty::backend::choice(r.open, options)),
                    _ => {}
                }
                Flow::Go
            })
            .map_err(|e| GenerateError::Failed(e.to_string()))?;
        if std::env::var_os("ASK").is_some() {
            println!("    written: {text:?}");
        }
        self.read.set(done.usage.prompt);
        Ok(Generation { text, choices, prompt_tokens: done.usage.prompt as usize, output_tokens: done.usage.output as usize })
    }
}

/// The guides as the app tells a provider of them: every page of docs/guide
fn guides() -> Vec<Guide> {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/guide"));
    let (mut dirs, mut all) = (vec![root.to_path_buf()], vec![]);
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()) {
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "md") {
                let text = std::fs::read_to_string(&p).unwrap();
                let of = |k: &str| text.lines().skip(1).take_while(|l| *l != "---").find_map(|l| l.strip_prefix(k)).unwrap_or_default().trim().to_string();
                all.push(Guide { id: p.strip_prefix(root).unwrap().with_extension("").to_string_lossy().into(), title: of("title:"), description: of("description:") });
            }
        }
    }
    all.sort_by(|a, b| a.id.cmp(&b.id));
    all
}

fn what(o: &Outcome) -> String {
    let one = |d: &Decision| match d {
        Decision::Go { target, .. } => target.place.clone(),
        Decision::Run { routine, .. } => routine.clone(),
        Decision::Do { action, args, .. } => format!("{action} {args:?}"),
        d => format!("{d:?}"),
    };
    match o {
        Outcome::Decided { decision, .. } => one(decision),
        // places it named among its words are what the panel offers
        Outcome::Answered { places, .. } if !places.is_empty() => places.iter().map(one).collect::<Vec<_>>().join(" | "),
        Outcome::Buttons { options, .. } => options.iter().map(one).collect::<Vec<_>>().join(" | "),
        o => format!("{o:?}"),
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let every: usize = args.get(2).map_or(20, |n| n.parse().expect("a number"));
    let from: usize = args.get(3).map_or(0, |n| n.parse().expect("a number"));
    let doing = args.get(4).is_some_and(|f| f == "doing");
    let live = commonty_monty_all::live().expect("the registry");
    let mut reg: Registry = commonty_monty::adapt::registry(&live.available(&commonty_monty_all::space()));
    // what the panel can do now
    reg.places.retain(|p| live.manifests().iter().flat_map(|m| &m.places).any(|q| q.id == p.id && q.params.is_empty()) && !["passwords.trash", "passwords.generator"].contains(&p.id.as_str()));
    reg.routines.clear();
    reg.actions.clear();
    if doing {
        reg.actions = commonty_monty::does::offered(&["search", "pages.new", "git.new-issue", "pages.new-event"].map(String::from));
    }
    let mut b = Box_ { engine: Ggml::new(), first: Cell::default(), read: Cell::default() };
    let began = Instant::now();
    let spec = LoadSpec { sha256: String::new(), context: 16_384, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: models::cores() };
    b.engine.load(&spec, args[1].as_ref(), None).expect("the model loads");
    println!("loaded in {:.1} s", began.elapsed().as_secs_f32());
    // asked as a device's small model is, or as a provider's
    let (route, settings, guides) = match args.get(4).map(String::as_str) {
        Some("provider" | "doing") => (Route::Provider, Settings::at_a_provider(), guides()),
        Some("device") => (Route::OwnBox, Settings::on_a_device(), vec![]),
        _ => (Route::OwnBox, Settings::on_a_box(), vec![]),
    };
    // SEED: a model writes with some chance; PAGES: only the cases about pages
    let seed = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
    let pages_only = std::env::var_os("PAGES").is_some();
    // CARDS: only what he does
    let cards_only = std::env::var_os("CARDS").is_some();
    let state = AppState { app: "files".into(), place: "files.home".into(), title: "files".into(), ..Default::default() };
    let ask = |b: &Box_, message: &str| {
        let i = Input { registry: &reg, guides: &guides, state: &state, shortlist: &[], memory: &[], history: &[], routine: None, message, allowed_tools: &[], seed, today: 1, roll: 1 };
        let began = Instant::now();
        let o = decide(b, route, &settings, &mut Extras::new(), &NoReference, &i, &mut |_| true);
        (o, b.first.get().as_secs_f32(), began.elapsed().as_secs_f32())
    };
    let (_, first, _) = ask(&b, "hi");
    println!("the start read, and the first word of the first answer: {first:.1} s; {} tokens in all", b.read.get());
    // only these, with what the model wrote: ASK="open my inbox|network"
    if let Ok(only) = std::env::var("ASK") {
        for m in only.split('|') {
            let (o, ..) = ask(&b, m);
            println!("{m}: {:.300}", what(&o));
        }
        return;
    }
    // as after five quiet minutes: the model let go, what it read of the start kept
    let kept = b.engine.take_start().expect("a start");
    b.engine = Ggml::new();
    let began = Instant::now();
    b.engine.load(&spec, args[1].as_ref(), None).expect("the model loads");
    b.engine.give_start(&kept);
    let (_, first, whole) = ask(&b, "hi");
    println!("let go, and asked again: {:.1} s to the first word; {} MB kept", began.elapsed().as_secs_f32() - whole + first, kept.len() / 1_000_000);
    let mut words = vec![];
    for m in ["How do I boil an egg?", "What can you do?", "Write a short birthday note for my sister Anna.", "Was ist die Hauptstadt von Australien?", "Was ist die Hauptstadt von Kanada?", "Wie hoch ist der Mont Blanc?", "What is the capital of Australia?", "Quelle est la capitale de la Suisse ?", "Wie lange kocht man Nudeln?", "¿Cuál es el río más largo de España?", "How many legs does a spider have?", "Schreib einen kurzen Gruß an meine Nachbarin.", "Combien de jours a une année bissextile ?", "do I have any unread mail?", "how do I share an album with my mum?", "what is on this page?"].into_iter().filter(|_| !pages_only) {
        let (o, first, whole) = ask(&b, m);
        let said = what(&o);
        println!("{first:.2} s, {:.1} words a second: {m}\n    {said}", said.split_whitespace().count() as f32 / (whole - first));
        words.push(first);
    }
    for (name, all) in [("plain", FACTS), ("fresh", FRESH)].into_iter().filter(|_| !pages_only && !cards_only) {
        let mut wrong = 0;
        for (m, right) in all {
            let (o, first, _) = ask(&b, m);
            let said = what(&o);
            if !right.iter().any(|r| said.contains(r)) {
                wrong += 1;
                println!("    {m}: {said:.200}");
            }
            words.push(first);
        }
        println!("{} {name} questions: {wrong} without the right answer (above)", all.len());
    }
    if doing && !pages_only {
        for (name, all) in [("tuned", DOING), ("fresh", DOING_FRESH)] {
            let mut wrong = 0;
            for (m, card) in all {
                let o = ask(&b, m).0;
                let said = what(&o);
                let does = matches!(&o, Outcome::Answered { places, .. } if places.iter().any(|d| matches!(d, Decision::Do { .. })));
                if does == card.is_empty() || !card.iter().all(|c| said.to_lowercase().contains(c)) {
                    wrong += 1;
                    println!("    {m}: {said:.300}");
                }
            }
            println!("{} {name} questions: {wrong} without the right card (above)", all.len());
        }
    }
    for m in HOW.iter().filter(|_| !pages_only && !cards_only) {
        println!("    how: {m}: {:.200}", what(&ask(&b, m).0));
    }
    // the cases about places and tours this app has, with nothing else to know
    let mut cases = vec![];
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../eval");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
    files.sort();
    for f in files {
        for l in std::fs::read_to_string(f).unwrap().lines() {
            let c: serde_json::Value = serde_json::from_str(l).unwrap();
            let (e, bare) = (&c["expect"], ["history", "memory", "routine"].iter().all(|k| c[*k].is_null()));
            let id = e["p"].as_str().or(e["r"].as_str());
            let known = commonty_monty::short::EXAMPLES.iter().chain(commonty_monty::short::MORE).any(|x| x.0 == c["message"]);
            if let Some(id) = id.filter(|id| bare && !known && e["i"].is_null() && e["alt"].is_null() && (reg.place(id).is_some() || reg.routine(id).is_some())) {
                let also: Vec<String> = c["accept"].as_array().into_iter().flatten().filter_map(|a| a["p"].as_str().or(a["r"].as_str())).map(String::from).collect();
                cases.push((c["message"].as_str().unwrap().to_string(), id.to_string(), also));
            }
        }
    }
    let cases: Vec<_> = cases.into_iter().skip(from).step_by(every).filter(|_| !cards_only).collect();
    let (mut right, mut offered, mut times) = (0, 0, vec![]);
    for (m, id, also) in &cases {
        let (o, _, whole) = ask(&b, m);
        let said = what(&o);
        let all: Vec<&str> = said.split(" | ").collect();
        if all.len() == 1 && (all[0] == id || also.iter().any(|a| a == all[0])) {
            right += 1;
        } else if all.contains(&id.as_str()) {
            offered += 1;
        } else {
            println!("    {m:?}: {said:.90}, not {id}");
        }
        times.push(whole);
    }
    println!("{} cases: {right} right, {offered} offered as a button; {:.2} s to a decision", cases.len(), median(times));
    println!("first word of an answer: {:.2} s", median(words));
}
