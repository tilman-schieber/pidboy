use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(name = "pidc", version, about = "P&ID DSL compiler")]
pub struct Cli {
    /// Treat warnings as errors
    #[arg(long, global = true)]
    pub strict: bool,

    /// Suppress output
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Verbose output
    #[arg(short, long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Compile a DSL file to SVG
    Compile {
        /// Input .pid file
        input: String,

        /// Output SVG file path
        #[arg(short, long)]
        output: Option<String>,

        /// Canvas width in SVG units
        #[arg(long)]
        width: Option<u32>,

        /// Canvas height in SVG units
        #[arg(long)]
        height: Option<u32>,

        /// Layout grid size (default: 80)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        grid: Option<u32>,

        /// Skip routing, draw direct connections
        #[arg(long)]
        no_route: bool,

        /// Pretty-print SVG output
        #[arg(long)]
        pretty: bool,

        /// Append a legend explaining every symbol used in the diagram
        #[arg(long)]
        legend: bool,

        /// Append a table of equipment/valve `data:` blocks
        #[arg(long)]
        table: bool,

        /// Diagram title, drawn bottom-right
        #[arg(long)]
        title: Option<String>,

        /// Footer line under the title (repeatable)
        #[arg(long)]
        footer: Vec<String>,
    },

    /// Validate a DSL file without generating output
    Check {
        /// Input .pid file
        input: String,
    },

    /// Dump the parsed AST for debugging
    DumpAst {
        /// Input .pid file
        input: String,
    },

    /// Open a .pid file in the browser editor
    Edit {
        /// Open this .pid file directly. Omit it to start at the workspace.
        input: Option<String>,

        /// Local port (workspace defaults to 8878, linked files use an available port)
        #[arg(long)]
        port: Option<u16>,

        /// Print the editor URL without opening a browser
        #[arg(long)]
        no_open: bool,

        /// Layout grid size (default: 80)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        grid: Option<u32>,
    },

    /// Serve the browser editor and print its URL
    Serve {
        /// Input .pid file (edits are saved back to this file)
        input: String,

        /// Port to listen on (localhost only)
        #[arg(long, default_value_t = 8877)]
        port: u16,

        /// Layout grid size (default: 80)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        grid: Option<u32>,
    },
}
