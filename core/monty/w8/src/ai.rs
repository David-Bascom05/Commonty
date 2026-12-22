//! The AI app (docs/design/ai.md): the chat, Connectors, models, providers
//! and rules screens as places. Rules are a place and never an action: the
//! model never sees or edits them (monty.md, Rules it keeps).

use crate::build::*;
use crate::{Expect, Phrasing};
use commonty_monty_api::{Effect, Manifest, Origin, Param, ParamType, Share};

pub fn manifest() -> Manifest {
    Manifest {
        app: "ai".to_string(),
        version: 1,
        places: vec![
            place("ai.chats", "AI chats", "Your chats with Commonty AI and Monty, searchable, in folders", &["conversations", "recents"], "ai/chats"),
            place("ai.new-chat", "New chat", "Start a new chat", &["ask the ai", "new conversation"], "ai/chats/new"),
            place("ai.connectors", "Connectors", "Choose which of your apps and services the AI may read, per service", &["data access", "what can the ai see"], "ai/connectors"),
            place("ai.models", "AI models", "The models on your devices and boxes, and the one each task uses", &["llm", "local models"], "ai/models"),
            place("ai.providers", "AI providers", "Outside providers you added with your own key, and their routes", &["api key", "openai", "claude key"], "ai/providers"),
            place("ai.rules", "AI rules", "What the AI may do: allow, ask and deny rules", &["permissions", "what may the ai do"], "ai/rules"),
            place("ai.routes", "AI routes", "Where each kind of AI job may run: this device, helpers, your boxes, community boxes", &["where does the ai run", "my devices only"], "ai/routes"),
            place("ai.agent", "Agent", "Coding and task sessions that run on your devices or in the cloud", &["code", "agent sessions"], "ai/agent"),
            place("ai.allowance", "AI allowance", "What you have earned and used for AI on community boxes", &["credits", "usage"], "ai/allowance"),
            place("ai.monty-memory", "Monty's memory", "What Monty remembers; edit it or switch it off", &["what do you remember", "forget"], "ai/monty/memory"),
        ],
        controls: vec![
            control("ai.add-provider", "ai.providers", "Add a provider"),
            control("ai.route-picker", "ai.routes", "Where AI may run"),
            control("ai.memory-switch", "ai.monty-memory", "Memory"),
        ],
        routines: vec![
            routine("ai.add-provider-tour", "Use your own AI provider key", "Show where to add an outside AI provider with your own key", vec![
                    go("ai.providers"),
                    point("ai.add-provider", "Add your provider here"),
                    say("Your key stays on your devices."),
                ]),
            routine("ai.keep-private", "Keep AI on my own devices", "Show how to limit AI to your devices and helpers", vec![
                    go("ai.routes"),
                    point("ai.route-picker", "Choose where AI may run"),
                    say("Choose My devices only."),
                ]),
            routine("ai.memory-tour", "See or turn off Monty's memory", "Show where Monty's notes are listed and the switch to turn memory off", vec![
                    go("ai.monty-memory"),
                    point("ai.memory-switch", "Memory is switched here"),
                ]),
        ],
        // Chat, rules and connectors take no action from Monty in this pull
        // request. Rules never will (monty.md).
        actions: vec![
            action("ai.start-chat", "Start a chat", "Start a new chat with a first message", vec![Param::new("first", ParamType::Text { max: 400 })], Effect::Change, "ai.chat.new"),
            action("ai.open-chat", "Open a chat", "Open one of your past chats", vec![item("chat", "chat")], Effect::Read, "ai.chat.open"),
        ],
        index: index(&["chat"], false),
        state: state(&[
            ("chat-title", Origin::Foreign, Share::Decide),
            ("route", Origin::App, Share::Decide),
            ("model", Origin::App, Share::Handoff),
        ]),
    }
}

pub fn phrasings() -> &'static [Phrasing] {
    use Expect::*;
    &[
        Phrasing {
            text: "show my past chats",
            expect: Go("ai.chats"),
        },
        Phrasing {
            text: "start a new chat",
            expect: Go("ai.new-chat"),
        },
        Phrasing {
            text: "which of my apps can the ai read",
            expect: Go("ai.connectors"),
        },
        Phrasing {
            text: "what models do I have",
            expect: Go("ai.models"),
        },
        Phrasing {
            text: "what is the ai allowed to do",
            expect: Go("ai.rules"),
        },
        Phrasing {
            text: "show my agent sessions",
            expect: Go("ai.agent"),
        },
        Phrasing {
            text: "how much ai have I used",
            expect: Go("ai.allowance"),
        },
        Phrasing {
            text: "what do you remember about me",
            expect: Go("ai.monty-memory"),
        },
        Phrasing {
            text: "I want to use my openai key",
            expect: Run("ai.add-provider-tour"),
        },
        Phrasing {
            text: "stop the ai leaving my devices",
            expect: Run("ai.keep-private"),
        },
        Phrasing {
            text: "turn off your memory",
            expect: Run("ai.memory-tour"),
        },
        Phrasing {
            text: "start a chat about my holiday plans",
            expect: Do("ai.start-chat"),
        },
        Phrasing {
            text: "open my chat about taxes",
            expect: Do("ai.open-chat"),
        },
        Phrasing {
            text: "why is the sky blue",
            expect: Hand,
        },
    ]
}
