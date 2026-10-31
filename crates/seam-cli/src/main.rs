//! `seam`: command-line front end of the Seam compiler.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use seam::check;
use seam::cost::chain_cost;
use seam::diag;
use seam::emit::emit;
use seam::examples;
use seam::mir::{FnId, Program};
use seam::source::SourceFile;
use seam::syntax::parser;

#[derive(Parser)]
#[command(name = "seam", version, about = "Compiler for the Seam language")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Parse and check a source file; print diagnostics.
    Check { file: PathBuf },
    /// Compile a source file to a data pack directory.
    Build {
        file: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Print the chain cost of every function in a source file.
    Cost { file: PathBuf },
    /// Write one of the built-in example programs as a data pack and print its costs.
    Example {
        /// `boss`
        name: String,
        #[arg(short, long)]
        out: PathBuf,
    },
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Check { file } | Command::Cost { file } | Command::Build { file, .. } => {
            check(&file)
        }
        Command::Example { name, out } => example(&name, &out),
    }
}

/// `check` parses and checks the file. `build` and `cost` stop there until
/// the lowering connects the checked program to the back end.
fn check(path: &Path) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let file = SourceFile::new(path.display().to_string(), text);
    let module = match parser::parse(&file) {
        Ok(module) => module,
        Err(diagnostics) => {
            eprint!("{}", diag::render(&file, &diagnostics));
            return ExitCode::FAILURE;
        }
    };
    match check::check(&module) {
        Ok(checked) => {
            eprint!("{}", diag::render(&file, &checked.warnings));
            println!(
                "ok: {} items in namespace `{}`, {} classes, {} functions",
                module.items.len(),
                module.namespace.name,
                checked.symbols.info.len(),
                checked.symbols.functions.len()
            );
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            eprint!("{}", diag::render(&file, &diagnostics));
            ExitCode::FAILURE
        }
    }
}

fn example(name: &str, out: &Path) -> ExitCode {
    let program: Program = match name {
        "boss" => examples::boss(),
        _ => {
            eprintln!("error: unknown example `{name}` (available: boss)");
            return ExitCode::FAILURE;
        }
    };
    let pack = emit(&program);
    if let Err(error) = pack.write_to(out) {
        eprintln!("error: cannot write {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    for path in pack.files.keys() {
        println!("wrote {}", out.join(path).display());
    }
    print_costs(&program);
    ExitCode::SUCCESS
}

fn print_costs(program: &Program) {
    for index in 0..program.functions.len() {
        let id = FnId(index);
        match chain_cost(program, id) {
            Ok(cost) => println!("cost {} = {cost}", program.resource(id)),
            Err(error) => println!("cost {} = unbounded ({error})", program.resource(id)),
        }
    }
}
