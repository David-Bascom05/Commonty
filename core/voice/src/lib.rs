//! Dictation (docs/design/dictation.md): everything between the microphone
//! (or a decoded file) and the text, with no system calls of its own. The
//! platform layers in the app capture audio and type the result; engines
//! run through `commonty-ai`.

pub mod amend;
pub mod api;
pub mod audio;
pub mod claims;
pub mod cleanup;
pub mod commands;
pub mod dictate;
pub mod dictator;
pub mod field;
pub mod history;
pub mod keys;
pub mod learn;
pub mod library;
pub mod marks;
pub mod meeting;
pub mod models;
pub mod pauses;
pub mod pipeline;
pub mod power;
pub mod recording;
pub mod rewrite;
pub mod select;
pub mod session;
pub mod settings;
pub mod spoken;
pub mod text;
pub mod tone;
pub mod transcript;
pub mod typing;
pub mod vocab;
