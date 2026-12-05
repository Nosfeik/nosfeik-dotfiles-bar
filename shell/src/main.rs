//! aylur-shell: bar, popups and backend services in one process.
use aylur_shell::{bus, ipc, services, ui, views};
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            let server = ipc::Server::bind()?;
            unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
            let _ = ui::scale::global();
            aylur_shell::theme::restore();
            services::start_all();
            server.start().map_err(|e| e.to_string())?;
            ui::run(views::ShellApp::new())
        }
        Some("-h" | "--help" | "help") => {
            println!(
                "usage: aylur-shell [command ...]\n\
                No arguments: start services and UI.\n\
                Commands: bar <left|top|toggle|default left|default top>, toggle <window>,\n\
                open <window>, close <window>, close-all, theme <dark|light|toggle>,\n\
                volume, notify, player, apps, wallpaper, clipboard, display, keyboard, rog, i3.\n\
                workspace <N|next|prev|next_on_output|prev_on_output> [--move|--send] [--dry-run]:\n\
                switch and tell picom the direction (_AYLUR_WS_DIR); works without the daemon.\n\
                dump <topic>: print the daemon's latest JSON value.\n\
                Backend subcommands match bar-daemon; listen is removed.\n\
                topics: {}",
                bus::TOPICS.join(", ")
            );
            Ok(())
        }
        Some(_) => {
            if let Some(value) = ipc::run_client(&args)? {
                println!("{value}");
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aylur-shell: {e}");
            ExitCode::FAILURE
        }
    }
}
