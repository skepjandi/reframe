use clap::Parser;

fn main() -> std::process::ExitCode {
    match reframe_xtask::run(reframe_xtask::Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
