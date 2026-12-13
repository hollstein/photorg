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
    /// Sort photos into original/ and quality/subject category folders
    /// using local vision models (no image leaves the machine).
    Organize(OrganizeArgs),
}

#[derive(Args, Debug)]
pub struct OrganizeArgs {
    /// Actually move/copy. Without this flag only the plan is printed.
    #[arg(long)]
    pub apply: bool,

    /// Input folder (top level only) or single image file.
    pub input: PathBuf,
}

#[derive(Args, Debug)]
pub struct DateRenameArgs {
    /// Actually rename. Without this flag only the plan is printed (dry-run).
    #[arg(long)]
    pub apply: bool,

    /// Input folder (top level only) or single image file.
    pub input: PathBuf,
}
