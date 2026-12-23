//! LiveBroadcaster — an OBS-style live streaming and recording studio with a Rune interface,
//! built on MediaKit Foundation (MKFF): MKFF decodes media sources and encodes / muxes the output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod audio;
mod config;
mod engine;
mod gpu;
mod gpu_compositor;
mod model;
mod monitor;
mod output;
mod sources;
#[cfg(test)]
mod tests;
mod ui;
mod video;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,live_broadcaster=info")).init();
    ui::run();
}
