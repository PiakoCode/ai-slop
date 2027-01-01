use std::process::ExitCode;

fn main() -> ExitCode {
    match melodic::run(std::env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("melodic: {error}");
            ExitCode::FAILURE
        }
    }
}
