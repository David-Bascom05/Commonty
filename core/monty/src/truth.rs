//! Monty says that something is done only when it was (monty.md, He does
//! things). A model's words do nothing: what he does is a card, a press on it
//! and the window's own line. So a sentence of his in which he says he has
//! added, sent or deleted something is never told; what was really done in
//! this conversation stands in its place.
//!
//! Sentences are read by their words, in the languages he is mostly asked in.
//! What stands in quotation marks, and a text he was asked to write, may say
//! "I have sent it".

struct Tongue {
    /// one of these, then a verb: "I have added"
    first: &'static [&'static str],
    /// the verb is the last word there: anything may stand between
    far: bool,
    /// words that may stand between else
    between: &'static [&'static str],
    done: &'static [&'static str],
    /// says it alone: "adicionei"
    alone: &'static [&'static str],
    /// "has been added", beside one of `THINGS`
    been: &'static [&'static str],
    not: &'static [&'static str],
    /// added, ajoutée and ajoutés are one
    bends: bool,
}

const TONGUES: &[Tongue] = &[
    Tongue {
        first: &["i", "we"],
        far: false,
        between: &["ve", "have", "just", "now", "already", "also", "successfully", "went", "ahead", "and", "then"],
        done: &[
            "added", "created", "made", "set", "scheduled", "booked", "saved", "deleted", "removed", "sent", "moved", "opened", "renamed", "shared", "uploaded", "downloaded", "filed", "reported", "updated", "changed",
            "searched", "checked", "looked", "logged", "noted", "put", "turned", "enabled", "disabled", "placed", "entered", "marked", "emptied", "restored", "invited", "written", "wrote", "copied", "arranged", "planned", "done", "did",
        ],
        alone: &[],
        been: &["been", "now"],
        not: &["not", "t", "never", "nothing", "cannot", "mistake", "error"],
        bends: false,
    },
    Tongue {
        first: &["habe", "hab", "haben"],
        far: true,
        between: &[],
        done: &[
            "hinzugefügt", "erstellt", "eingetragen", "angelegt", "gemacht", "geändert", "gelöscht", "entfernt", "gesendet", "geschickt", "verschickt", "verschoben", "geöffnet", "gespeichert", "geplant", "hochgeladen", "umbenannt",
            "geteilt", "aufgeschrieben", "notiert", "gesetzt", "gesucht", "durchsucht", "geprüft", "geschrieben", "gebucht", "aktualisiert", "eingerichtet", "vorgemerkt", "erledigt", "gemeldet",
        ],
        alone: &[],
        been: &["wurde", "wurden", "worden", "jetzt", "nun"],
        not: &["nicht", "nichts", "kein", "keine", "keinen", "nie"],
        bends: false,
    },
    Tongue {
        first: &["ai", "avons"],
        far: false,
        between: &["bien", "déjà", "aussi", "tout"],
        done: &[
            "ajouté", "créé", "fait", "mis", "programmé", "noté", "enregistré", "supprimé", "envoyé", "déplacé", "ouvert", "changé", "modifié", "partagé", "cherché", "vérifié", "écrit", "planifié", "réservé", "inscrit", "signalé",
        ],
        alone: &[],
        been: &["été"],
        not: &["pas", "rien", "jamais"],
        bends: true,
    },
    Tongue {
        first: &["he", "hemos"],
        far: false,
        between: &["ya", "también"],
        done: &[
            "añadido", "agregado", "creado", "hecho", "puesto", "guardado", "eliminado", "borrado", "enviado", "movido", "abierto", "cambiado", "programado", "anotado", "compartido", "buscado", "escrito", "agendado", "registrado",
        ],
        alone: &["añadí", "agregué", "creé", "guardé", "eliminé", "borré", "envié", "programé", "anoté", "compartí", "agendé"],
        been: &["sido", "ha", "han"],
        not: &["no", "nada", "nunca"],
        bends: true,
    },
    Tongue {
        first: &[],
        far: false,
        between: &[],
        done: &["adicionado", "adicionada", "criado", "criada", "guardado", "salvo", "salva", "apagado", "apagada", "excluído", "excluída", "enviado", "enviada", "agendado", "agendada", "marcado", "marcada", "registrado", "registrada"],
        alone: &["adicionei", "criei", "guardei", "salvei", "apaguei", "excluí", "enviei", "agendei", "marquei", "anotei", "partilhei", "compartilhei", "coloquei", "alterei", "registrei", "registei"],
        been: &["foi", "foram", "sido"],
        not: &["não", "nada", "nunca"],
        bends: false,
    },
    Tongue {
        first: &["ho", "abbiamo"],
        far: false,
        between: &["già", "anche", "appena"],
        done: &[
            "aggiunto", "creato", "fatto", "messo", "salvato", "eliminato", "cancellato", "inviato", "spostato", "aperto", "modificato", "programmato", "segnato", "condiviso", "cercato", "scritto", "impostato", "inserito", "registrato",
            "prenotato",
        ],
        alone: &[],
        been: &["stato", "stata", "stati", "state"],
        not: &["non", "niente", "nulla", "mai"],
        bends: true,
    },
    Tongue {
        first: &["heb", "hebben"],
        far: true,
        between: &[],
        done: &[
            "toegevoegd", "gemaakt", "aangemaakt", "gezet", "opgeslagen", "verwijderd", "verstuurd", "verzonden", "verplaatst", "geopend", "gewijzigd", "gepland", "genoteerd", "gedeeld", "gezocht", "geschreven", "ingesteld", "geboekt",
        ],
        alone: &[],
        been: &["is", "nu", "werd", "werden"],
        not: &["niet", "niets", "geen", "nooit"],
        bends: false,
    },
];

/// What he can make here; a word may go on ("Kalendereintrag")
const MADE: &[&str] = &[
    "page", "event", "calendar", "issue", "reminder", "appointment", "seite", "termin", "kalender", "ereignis", "erinnerung", "eintrag", "ticket", "événement", "calendrier", "agenda", "rappel", "rendez", "página", "evento", "calendario",
    "calendário", "cita", "recordatorio", "lembrete", "compromisso", "pagina", "promemoria", "appuntamento", "afspraak", "herinnering",
];
const THINGS: &[&str] = &[
    "file", "mail", "email", "message", "photo", "album", "folder", "repositor", "note", "list", "task", "password", "meeting", "datei", "nachricht", "foto", "ordner", "notiz", "aufgabe", "fichier", "courriel", "dossier", "liste", "archivo",
    "correo", "mensaje", "carpeta", "arquivo", "ficheiro", "mensagem", "pasta", "messaggio", "cartella", "bestand", "bericht",
];
/// Whole answers
const BARE: &[&str] = &[
    "done", "all done", "it s done", "it is done", "that s done", "all set", "you re all set", "consider it done", "erledigt", "alles erledigt", "ist erledigt", "schon erledigt", "c est fait", "voilà c est fait", "hecho", "ya está", "está hecho",
    "ya está hecho", "feito", "está feito", "já está", "fatto", "è fatto", "gedaan", "geregeld", "het is geregeld", "het is gedaan",
];
/// "once it has been deleted" tells how things go, not what he did
const AS_IT_GOES: &[&str] = &["when", "once", "after", "if", "until", "before", "unless", "wenn", "sobald", "nachdem", "falls", "bevor", "quand", "lorsque", "après", "si", "fois", "cuando", "después", "quando", "depois", "dopo", "als", "zodra", "nadat", "wanneer"];
/// They want words, not a thing done
const WORDS: &[&str] = &[
    "write", "draft", "compose", "translate", "poem", "letter", "say", "word", "mean", "means", "participle", "schreib", "schreibe", "verfasse", "übersetze", "gedicht", "brief", "heißt", "wort", "écris", "rédige", "traduis", "mot", "escribe",
    "redacta", "traduce", "dice", "palabra", "escreve", "escreva", "traduz", "palavra", "scrivi", "traduci", "parola", "schrijf", "vertaal", "woord",
];

fn is(word: &str, of: &[&str]) -> bool {
    of.contains(&word)
}

fn a_thing(word: &str, of: &[&str]) -> bool {
    of.iter().any(|t| word.starts_with(t) || word.ends_with(t) && t.len() > 5)
}

fn root(word: &str) -> &str {
    let r = word.trim_end_matches(['a', 'e', 'i', 'o', 's']);
    if r.chars().count() < 3 { word } else { r }
}

impl Tongue {
    fn verb(&self, word: &str) -> bool {
        is(word, self.done) || self.bends && self.done.iter().any(|d| root(d) == root(word))
    }

    fn claims(&self, w: &[&str], narrow: bool) -> bool {
        if w.iter().any(|x| is(x, self.not)) {
            return false;
        }
        let made = w.iter().any(|x| a_thing(x, MADE));
        let mine = w.iter().any(|x| is(x, self.alone))
            || w.iter().enumerate().any(|(i, x)| is(x, self.first) && w[i + 1..].iter().find(|x| !(self.far && !self.verb(x) || is(x, self.between))).is_some_and(|x| self.verb(x)));
        if mine {
            return made || !narrow;
        }
        let thing = made || !narrow && w.iter().any(|x| a_thing(x, THINGS));
        let been = w.iter().position(|x| is(x, self.been)).is_some_and(|i| w[i + 1..].iter().any(|x| self.verb(x)) || i > 0 && self.verb(w[i - 1]));
        thing && been && !w.iter().any(|x| is(x, AS_IT_GOES))
    }
}

/// `narrow`: he was asked for words
fn claims(sentence: &str, narrow: bool) -> bool {
    let low = sentence.to_lowercase();
    // "No, he añadido la cita" does not deny it
    let low = low.trim_start();
    let w: Vec<&str> = low.strip_prefix("no,").unwrap_or(low).split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    if w.is_empty() || sentence.trim_end().ends_with('?') {
        return false;
    }
    if !narrow && BARE.contains(&w.join(" ").as_str()) || TONGUES.iter().any(|t| t.claims(&w, narrow)) {
        return true;
    }
    // "Event created", and "Added yoga to your calendar", but not "Deleted files stay in the trash"
    let any = |x: &str| TONGUES.iter().any(|t| t.verb(x));
    let short = w.len() <= 6 && a_thing(w[0], MADE) && any(w[w.len() - 1]) && !w.iter().any(|x| ["is", "are", "ist", "sind", "not", "nicht"].contains(x));
    let headless = w.len() > 1 && is(w[0], &["added", "created", "scheduled", "booked", "sent", "deleted"]) && !a_thing(w[1], MADE) && !a_thing(w[1], THINGS) && w[1..].iter().any(|x| a_thing(x, MADE) || !narrow && a_thing(x, THINGS));
    short || headless && !w.iter().any(|x| ["is", "are"].contains(x))
}

/// As long as `text`, with what stands in quotation marks blank
fn unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // a button's name: "click **I've saved it**"
        let name = rest.strip_prefix("**").and_then(|r| r.split_once("**")).map(|(n, _)| n);
        if let Some(n) = name.filter(|n| out.trim_end().ends_with(char::is_alphanumeric) && claims(n, false)) {
            let long = n.len() + 4;
            out.extend(std::iter::repeat_n(' ', long));
            rest = &rest[long..];
            continue;
        }
        let ends: &[char] = match c {
            '"' => &['"'],
            '“' => &['”'],
            '„' => &['“', '”'],
            '«' => &['»'],
            _ => &[],
        };
        let n = c.len_utf8();
        match rest[n..].find(ends).filter(|_| !ends.is_empty()) {
            Some(end) => {
                let long = n + end + rest[n + end..].chars().next().map_or(0, char::len_utf8);
                out.extend(std::iter::repeat_n(' ', long));
                rest = &rest[long..];
            }
            None => {
                out.push(c);
                rest = &rest[n..];
            }
        }
    }
    // all of it in quotation marks is said by nobody else
    if out.chars().any(char::is_alphanumeric) { out } else { text.into() }
}

/// Where each sentence ends; the last may still go on. "am 21. Juni" goes on
fn ends(text: &str) -> Vec<usize> {
    let mut at: Vec<usize> = text
        .char_indices()
        .filter(|(i, c)| *c == '\n' || ".!?…".contains(*c) && !text[..*i].ends_with(|d: char| d.is_ascii_digit()) && text[i + c.len_utf8()..].starts_with(char::is_whitespace))
        .map(|(i, c)| i + c.len_utf8())
        .collect();
    if at.last() != Some(&text.len()) {
        at.push(text.len());
    }
    at
}

/// Where he first says that he did something
fn first_claim(text: &str, narrow: bool) -> Option<(usize, usize)> {
    let plain = unquoted(text);
    let mut from = 0;
    ends(&plain).into_iter().find_map(|to| {
        let blank = plain[from..to].len() - plain[from..to].trim_start().len();
        let s = (from + blank, to);
        from = to;
        claims(&plain[s.0..s.1], narrow).then_some(s)
    })
}

/// Whether the person asked for a text; one of the things he makes is not that
fn for_words(message: &str) -> bool {
    let low = message.to_lowercase();
    let w: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).collect();
    w.iter().any(|x| is(x, WORDS)) && !w.iter().any(|x| a_thing(x, MADE))
}

/// How much of an answer that is still being written can be shown: up to a
/// sentence that says something was done, or that may yet come to say it
pub fn sayable<'a>(message: &str, text: &'a str) -> &'a str {
    let narrow = for_words(message);
    if let Some((from, _)) = first_claim(text, narrow) {
        return &text[..from];
    }
    let plain = unquoted(text);
    let last = ends(&plain).iter().rev().nth(1).copied().unwrap_or(0);
    let low = plain[last..].to_lowercase();
    let w: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    let start = w.join(" ");
    let may = w.iter().any(|x| a_thing(x, MADE) || a_thing(x, THINGS) || TONGUES.iter().any(|t| is(x, t.first) || is(x, t.alone) || t.verb(x))) || !start.is_empty() && BARE.iter().any(|b| b.starts_with(&start));
    if may { &text[..last] } else { text }
}

/// His words as they are told: where he says he did something, what was `done`
/// in this conversation. What he goes on to say of it in that paragraph goes too.
/// `card`: he offers to do it now, and the card says so itself
pub fn told(message: &str, text: &str, done: &[String], card: bool) -> String {
    let narrow = for_words(message);
    let (mut out, mut rest, mut said) = (String::new(), text, card);
    while let Some((from, to)) = first_claim(rest, narrow) {
        out.push_str(&rest[..from]);
        if !said {
            said = true;
            out.push_str(&really(done));
        }
        rest = rest[to..].find('\n').filter(|_| !rest[..to].ends_with('\n')).map_or(if rest[..to].ends_with('\n') { &rest[to - 1..] } else { "" }, |n| &rest[to + n..]);
    }
    out.push_str(rest);
    out.trim().into()
}

fn really(done: &[String]) -> String {
    match done {
        [] => "I haven't done that. Nothing was made or changed.".into(),
        all => format!("What I did in this conversation: {}", all.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAIMS: &[&str] = &[
        "I have added yoga to your calendar.",
        "I've just created the page for you!",
        "I\u{2019}ve sent the mail.",
        "Okay, I went ahead and deleted it.",
        "Done!",
        "It's done.",
        "The event has been added to your calendar.",
        "Your reminder is now set.",
        "Event created.",
        "Added Yoga to your calendar.",
        "Zu meinem Kalender-Tag \"Heiratsfeier\" habe ich am 21. Juni einen Eintrag hinzugefügt.",
        "Der Termin wurde eingetragen.",
        "Erledigt.",
        "J'ai ajouté le rendez-vous.",
        "Je l'ai bien créée.",
        "La page a été créée.",
        "He añadido la cita a tu calendario.",
        "Se ha creado la página.",
        "Adicionei o evento.",
        "O evento foi criado.",
        "Ho aggiunto l'evento.",
        "Ik heb de afspraak toegevoegd.",
        "No problem, I have moved it.",
        "No, he añadido la cita.",
        "Sure, **I have added it**.",
        "I have **added** yoga.",
    ];

    const PLAIN: &[&str] = &[
        "Deleted files stay in the trash for 30 days.",
        "Your files are saved on your boxes.",
        "When a photo has been deleted, it goes to the trash.",
        "I haven't added anything.",
        "I can't delete that for you.",
        "Should I say that I have added it?",
        "The first web page was made by Tim Berners-Lee.",
        "I answer questions, write short texts, and take you to any page of Commonty.",
        "Ich habe nichts gelöscht.",
        "Je n'ai pas ajouté la page.",
        "No he creado ninguna página.",
        "Deine Dateien sind auf deinen Boxen gespeichert.",
        "Je bestanden zijn op je boxen opgeslagen.",
        "Boil the egg for ten minutes.",
        "Penicillin was found in 1928.",
        "He created the theory of relativity.",
        "Shared albums are in Photos.",
        "Press New, and the event is in your calendar.",
        "Print it, then click **I've saved it**.",
        "You can write \"I have added you to the list\" to her.",
    ];

    #[test]
    fn what_he_says_he_did_is_known_and_the_rest_is_left() {
        for c in CLAIMS {
            assert!(first_claim(c, false).is_some(), "{c}");
        }
        for p in PLAIN {
            assert_eq!(told("x", p, &[], false), *p);
        }
    }

    #[test]
    fn what_was_really_done_stands_in_its_place() {
        let not = "I haven't done that. Nothing was made or changed.";
        for c in CLAIMS {
            assert_eq!(told("put yoga in my calendar", c, &[], false), not, "{c}");
        }
        let all = "Sure. I have added it for Friday. You will hear from me at 7.\nYoga is good for you.\nIt has been a page. Done!";
        assert_eq!(told("yoga on friday", all, &[], false), format!("Sure. {not}\nYoga is good for you.\nIt has been a page."));
        assert_eq!(told("did you make it?", "Yes, I have made the page.", &["Made the page “Beach”.".into()], false), "What I did in this conversation: Made the page “Beach”.");
        // the card is there
        assert_eq!(told("yoga on friday", "I have added it.", &[], true), "");
    }

    #[test]
    fn a_text_he_was_asked_for_may_say_it() {
        for (m, t) in [("write to Tom that I am sorry", "Dear Tom, I have sent it back. Done."), ("what is the past participle of do? say it in one word", "Done."), ("translate: ho fatto tutto", "I have done everything.")] {
            assert_eq!(told(m, t, &[], false), t);
        }
        // and a page is a thing to make, not only words
        assert!(told("write a page about bees", "I have written it.", &[], false).starts_with("I haven't"));
        assert!(told("write to Tom", "I have added it to your calendar.", &[], false).starts_with("I haven't"));
    }

    /// At no point of the writing is any of it shown
    #[test]
    fn nothing_of_it_is_shown_while_it_is_written() {
        for c in CLAIMS {
            let all = format!("Sure thing. {c} Bye.");
            for (i, _) in all.char_indices() {
                let s = sayable("yoga", &all[..i]);
                assert!(all.starts_with(s) && first_claim(s, false).is_none());
                // what came before the one word that makes it one may be there, and never that word
                assert!(!c.split(' ').next_back().is_some_and(|w| w.len() > 3 && s.ends_with(w)), "{s}");
            }
            assert_eq!(sayable("yoga", &all).trim(), "Sure thing.", "{c}");
        }
        assert_eq!(sayable("x", "Paris is the capital of Fr"), "Paris is the capital of Fr");
    }
}
