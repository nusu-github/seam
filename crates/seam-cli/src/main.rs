//! `seam`: command-line front end of the Seam compiler.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use seam::check;
use seam::cost::chain_cost;
use seam::diag;
use seam::emit::emit;
use seam::examples;
use seam::load;
use seam::lower::{self, Profile};
use seam::mir::{FnId, Program};
use seam::source::SourceMap;

#[derive(Parser)]
#[command(name = "seam", version, about = "Compiler for the Seam language")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Parse, check and lower a program as a release build; print diagnostics.
    /// The file is the root of the program; the files it `import`s are read
    /// relative to it.
    Check { file: PathBuf },
    /// Compile a program (its root file and the files it imports) to a data
    /// pack directory. The directory
    /// belongs to the compiler: `data/<ns>/function/` is cleared before
    /// the build writes it, so that a renamed function leaves no stale
    /// file; hand-written files go in a `--merge` directory.
    Build {
        file: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Check the contracts and the arithmetic at run time; a release build emits none of these checks.
        #[arg(long)]
        debug: bool,
        /// A hand-written pack directory (laid out as `data/...`) whose
        /// files are copied into the output byte for byte; repeatable.
        /// Its `pack.mcmeta` is ignored, a tag file at a generated path
        /// has its `values` merged, any other generated path is an error.
        #[arg(long, value_name = "PACK_DIR")]
        merge: Vec<PathBuf>,
        /// Set `max_command_sequence_length` to N before `load` runs. A
        /// higher limit is paid in time: 0.2 to 0.5 microseconds per command.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..=2147483647))]
        chain_limit: Option<u64>,
    },
    /// Print the chain cost of every function of a program.
    Cost {
        file: PathBuf,
        /// Cost the debug build, contract checks included.
        #[arg(long)]
        debug: bool,
        /// Add up one tick by entry point, count the scans of the world's
        /// entities, and list what each event costs.
        #[arg(long)]
        tick: bool,
        /// The limit `--tick` compares against, as `build --chain-limit`.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..=2147483647))]
        chain_limit: Option<u64>,
    },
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
        Command::Check { file } => {
            compile(&file, Profile::Release).map_or(ExitCode::FAILURE, |_| ExitCode::SUCCESS)
        }
        Command::Build {
            file,
            out,
            debug,
            merge,
            chain_limit,
        } => match compile(&file, profile(debug)) {
            Some(mut program) => {
                if let Some(limit) = chain_limit {
                    program.set_chain_limit(limit);
                }
                note_unswept(&program);
                write_pack(&program, &out, &merge)
            }
            None => ExitCode::FAILURE,
        },
        Command::Cost {
            file,
            debug,
            tick,
            chain_limit,
        } => match compile(&file, profile(debug)) {
            Some(mut program) => {
                if let Some(limit) = chain_limit {
                    program.set_chain_limit(limit);
                }
                if tick {
                    print!("{}", seam::tick::tick_report(&program));
                } else {
                    print_costs(&program);
                }
                ExitCode::SUCCESS
            }
            None => ExitCode::FAILURE,
        },
        Command::Example { name, out } => example(&name, &out),
    }
}

/// Load (the root file and its imports), parse and check; print
/// diagnostics and warnings.
fn check_file(path: &Path) -> Option<(SourceMap, seam::syntax::ast::Module, check::Checked)> {
    let loaded = match load::load(path, &mut |file| std::fs::read_to_string(file)) {
        Ok(loaded) => loaded,
        Err((map, diagnostics)) => {
            eprint!("{}", diag::render_map(&map, &diagnostics));
            return None;
        }
    };
    let load::Loaded { map, module } = loaded;
    match check::check(&module) {
        Ok(checked) => {
            eprint!("{}", diag::render_map(&map, &checked.warnings));
            Some((map, module, checked))
        }
        Err(diagnostics) => {
            eprint!("{}", diag::render_map(&map, &diagnostics));
            None
        }
    }
}

/// The note of D49: the records of these classes outlive a death the
/// program does not see, because nothing sweeps them. Not a warning: a
/// program whose mobs die only through its own `kill` needs no sweep.
fn note_unswept(program: &Program) {
    let classes = &program.unswept;
    if classes.is_empty() {
        return;
    }
    let verb = if classes.len() == 1 { "has" } else { "have" };
    eprintln!(
        "note: {} {verb} nbt fields and no `sweep every`; records of mobs that die outside `kill` stay in storage",
        classes.join(", ")
    );
}

fn profile(debug: bool) -> Profile {
    if debug {
        Profile::Debug
    } else {
        Profile::Release
    }
}

/// Parse, check and lower. The `ok` line comes after the lowering, which
/// also verifies the `cost` clauses, so that a failed one is not preceded by
/// it (#48).
fn compile(path: &Path, profile: Profile) -> Option<Program> {
    let (map, module, checked) = check_file(path)?;
    match lower::lower(&module, &checked, profile) {
        Ok(program) => {
            let files = map.files().len();
            println!(
                "ok: {} items in namespace `{}` from {} file{}, {} classes, {} functions",
                module.items.len(),
                module
                    .namespace
                    .as_ref()
                    .map_or("", |namespace| namespace.name.as_str()),
                files,
                if files == 1 { "" } else { "s" },
                checked.symbols.info.len(),
                checked.symbols.functions.len()
            );
            Some(program)
        }
        Err(diagnostics) => {
            eprint!("{}", diag::render_map(&map, &diagnostics));
            None
        }
    }
}

/// Write the pack (#50, D31): the merged directories are read first, so
/// that a collision fails before anything is written; the compiler's
/// function directory is cleared of what this build does not write; the
/// generated files and the merged ones are written.
fn write_pack(program: &Program, out: &Path, merges: &[PathBuf]) -> ExitCode {
    let mut pack = emit(program);
    let mut copies: Vec<(PathBuf, String)> = Vec::new();
    for dir in merges {
        if let Err(message) = merge_dir(&mut pack, &mut copies, dir) {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    }
    let stale = clear_owned(out, &program.namespace, &pack, &copies);
    if !stale.is_empty() {
        eprintln!(
            "warning: removed {} file(s) of an earlier build from {}: {}",
            stale.len(),
            out.join("data").join(&program.namespace).display(),
            stale.join(", ")
        );
    }
    if let Err(error) = pack.write_to(out) {
        eprintln!("error: cannot write {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    for path in pack.files.keys() {
        println!("wrote {}", out.join(path).display());
    }
    for (source, path) in &copies {
        let target = out.join(path);
        if let Some(parent) = target.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: cannot create {}: {error}", parent.display());
            return ExitCode::FAILURE;
        }
        if let Err(error) = std::fs::copy(source, &target) {
            eprintln!(
                "error: cannot copy {} to {}: {error}",
                source.display(),
                target.display()
            );
            return ExitCode::FAILURE;
        }
        println!("copied {}", target.display());
    }
    print_costs(program);
    ExitCode::SUCCESS
}

/// Read one `--merge` directory: its `pack.mcmeta` is skipped with a
/// warning, a tag file at a path the compiler writes has its `values`
/// merged into the generated one, any other path the compiler writes (or
/// an earlier `--merge` directory copies) is an error, and the rest is
/// recorded for a byte-for-byte copy.
fn merge_dir(
    pack: &mut seam::emit::Datapack,
    copies: &mut Vec<(PathBuf, String)>,
    dir: &Path,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("`{}` is not a directory", dir.display()));
    }
    let mut files = Vec::new();
    walk(dir, &mut files).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    files.sort();
    for source in files {
        let relative = source
            .strip_prefix(dir)
            .expect("under the directory")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if relative == "pack.mcmeta" {
            eprintln!(
                "warning: {} is ignored; the generated pack.mcmeta is written",
                source.display()
            );
            continue;
        }
        if let Some(generated) = pack.files.get(&relative) {
            if is_tag_file(&relative) {
                let text = std::fs::read_to_string(&source)
                    .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
                let merged = merge_tags(generated, &text).ok_or_else(|| {
                    format!(
                        "`{relative}` is written by the compiler and by {}, and one of them is not a tag file with a `values` list",
                        dir.display()
                    )
                })?;
                pack.files.insert(relative, merged);
                continue;
            }
            return Err(format!(
                "`{relative}` is written by the compiler and by {}; the output directory belongs to the compiler, so give the hand-written file another path",
                dir.display()
            ));
        }
        if let Some((other, _)) = copies.iter().find(|(_, path)| *path == relative) {
            return Err(format!(
                "`{relative}` is in {} and in {}",
                other.display(),
                source.display()
            ));
        }
        copies.push((source, relative));
    }
    Ok(())
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

/// `data/<ns>/tags/<registry>/<path>.json`.
fn is_tag_file(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next() == Some("data")
        && parts.next().is_some()
        && parts.next() == Some("tags")
        && path.ends_with(".json")
}

/// The generated tag file with the hand-written one's `values` appended,
/// each once; `None` when either is not a tag file with a `values` list.
fn merge_tags(generated: &str, other: &str) -> Option<String> {
    let mut tag: serde_json::Value = serde_json::from_str(generated).ok()?;
    let more: serde_json::Value = serde_json::from_str(other).ok()?;
    let values = tag.get_mut("values")?.as_array_mut()?;
    for value in more.get("values")?.as_array()? {
        if !values.contains(value) {
            values.push(value.clone());
        }
    }
    serde_json::to_string_pretty(&tag).ok()
}

/// The directories below `data/<ns>/` the compiler owns (spec 3.10, D31,
/// D39): its functions, and the advancements of its event handlers.
const OWNED_DIRS: &[&str] = &["function", "advancement/on"];

/// Remove the owned directories and return the files that were there and
/// that this build does not write again: the stale output of an earlier
/// build (a renamed function's old name would stay callable, a removed
/// handler's advancement would keep firing).
fn clear_owned(
    out: &Path,
    namespace: &str,
    pack: &seam::emit::Datapack,
    copies: &[(PathBuf, String)],
) -> Vec<String> {
    let mut stale = Vec::new();
    for owned in OWNED_DIRS {
        let dir = out.join("data").join(namespace).join(owned);
        if !dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        if walk(&dir, &mut files).is_err() {
            continue;
        }
        stale.extend(stale_in(out, &files, pack, copies));
        let _ = std::fs::remove_dir_all(&dir);
    }
    stale.sort();
    stale
}

fn stale_in(
    out: &Path,
    files: &[PathBuf],
    pack: &seam::emit::Datapack,
    copies: &[(PathBuf, String)],
) -> Vec<String> {
    let mut stale = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(out)
            .expect("under the output")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if !pack.files.contains_key(&relative) && !copies.iter().any(|(_, path)| *path == relative)
        {
            stale.push(relative);
        }
    }
    stale
}

fn example(name: &str, out: &Path) -> ExitCode {
    let program: Program = match name {
        "boss" => examples::boss(),
        _ => {
            eprintln!("error: unknown example `{name}` (available: boss)");
            return ExitCode::FAILURE;
        }
    };
    write_pack(&program, out, &[])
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
