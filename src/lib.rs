//! Advanced TaskManager engine, shared by the app (`atm.exe`) and the console
//! command-line companion (`atmc.exe`): sampling, Windows queries, analysis, clean-up,
//! the user interface and the command-line interface.

pub mod cleanup;
pub mod cli;
pub mod collector;
pub mod config;
pub mod disk;
pub mod etw;
pub mod intel;
pub mod netinfo;
pub mod netmon;
pub mod nt;
pub mod pdh;
pub mod projects;
pub mod queries;
pub mod sys;
pub mod tools;
pub mod ui;
pub mod util;
