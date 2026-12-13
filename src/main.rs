mod cli;
mod commands;
mod metadata;
mod naming;
mod scan;

use std::process::ExitCode;

use clap::Parser;

use cli::{Cli, Tool};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let code = match cli.tool {
        Tool::DateRename(args) => commands::date_rename::run(&args.input, args.apply),
    };
    ExitCode::from(code)
}
