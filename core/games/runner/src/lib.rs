//! The runner inside a game server's VM (docs/design/games.md): one egg,
//! installed and run, spoken to by the host over a socket.
pub mod confined;
pub mod console;
pub mod control;
pub mod ending;
pub mod exchange;
pub mod files;
pub mod game;
pub mod ids;
pub mod mods;
pub mod packs;
pub mod players;
pub mod query;
pub mod rcon;
pub mod serve;
pub mod shipped;
pub mod webrcon;
pub mod world;
