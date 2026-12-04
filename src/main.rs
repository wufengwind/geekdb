//! GeekDB command line front end.
//!
//! GeekDB is an embedded database: the product surface is the Rust API
//! (`geekdb::Database` for v0.1, [`geekdb::v1::Database`] for v1) and this
//! binary is a debug entry point on top of it (`spec/v1/api.md` §3). Two
//! engines are reachable:
//!
//! ```text
//! geekdb --data-dir DIR [--execute SQL | --file PATH]   v0.1 engine (behaviour unchanged)
//! geekdb v1 <data_dir> [-c SQL | --file PATH] [-i] [--stats] [--explain SQL]
//!                                                        v1 kernel: pager, B+Tree, WAL,
//!                                                        buffer pool, executor; -i or a
//!                                                        bare terminal opens the shell
//! geekdb shell <data_dir> [--config k=v] [--stats]      standalone v1 interactive shell
//! geekdb migrate <v0_dir> <v1_dir>                      v0.1 catalog -> new v1 database
//! geekdb checkpoint <data_dir>                          explicit v1 checkpoint
//! ```
//!
//! `geekdb --help` prints the single canonical usage text
//! ([`cli::legacy::USAGE`]), which documents both engines and the tools.

mod cli;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match dispatch(&args) {
        Ok(()) => 0,
        Err(err) => {
            // `CliError::reported` carries only an exit code: the shell has
            // already printed every statement error where it happened.
            if !err.message.is_empty() {
                eprintln!("error: {}", err.message);
                if let Some(note) = &err.note {
                    eprintln!("note: {note}");
                }
            }
            // Historical behaviour: usage failures point at the help text.
            if err.code == 2 {
                eprintln!("try `geekdb --help`");
            }
            err.code
        }
    };
    if code != 0 {
        std::process::exit(code as i32);
    }
}

/// Route to the requested subcommand. Without a subcommand the v0.1 front end
/// runs exactly as it did before the v1 kernel existed, so all historical
/// behaviour (output shapes, exit codes, stdin handling, help text) is
/// preserved.
fn dispatch(args: &[String]) -> Result<(), cli::CliError> {
    let Some(first) = args.first() else {
        return cli::legacy::run(args);
    };
    match first.as_str() {
        "v1" => cli::v1::run(&args[1..]),
        "shell" => cli::shell::run(&args[1..]),
        "migrate" => cli::tools::migrate(&args[1..]),
        "checkpoint" => cli::tools::checkpoint(&args[1..]),
        "help" => cli::legacy::run(&["--help".to_string()]),
        // `-h`/`--help` and every other flag belong to the v0.1 front end: the
        // help text is shared, and unknown flags keep exiting with 2.
        other if other.starts_with('-') => cli::legacy::run(args),
        unknown => Err(cli::CliError::usage(format!(
            "unknown subcommand: {unknown} \
             (expected v1, shell, migrate, checkpoint, or a v0.1 option such as \
             --data-dir; see `geekdb --help`)"
        ))),
    }
}
