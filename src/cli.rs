use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// photorg — organize photos from the command line.
#[derive(Parser, Debug)]
#[command(name = "photorg", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub tool: Tool,
}

#[derive(Subcommand, Debug)]
pub enum Tool {
    /// Rename image files by the date they were taken (EXIF metadata).
    DateRename(DateRenameArgs),
}

#[derive(Args, Debug)]
pub struct DateRenameArgs {
    /// Actually rename. Without this flag only the plan is printed (dry-run).
    #[arg(long)]
    pub apply: bool,

    /// Input folder (top level only) or single image file.
    pub input: PathBuf,
}
