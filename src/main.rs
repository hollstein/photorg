mod classify;
mod cli;
mod commands;
mod features;
mod metadata;
mod naming;
mod scan;
mod vision;

use std::process::ExitCode;

use clap::Parser;

use cli::{Cli, Tool};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let code = match cli.tool {
        Tool::DateRename(args) => commands::date_rename::run(&args.input, args.apply),
        Tool::Organize(args) => commands::organize::run(&args.input, args.apply),
    };
    ExitCode::from(code)
}
