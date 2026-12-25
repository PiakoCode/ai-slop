use clap::Parser;
use img2ascii::cli::Cli;

fn main() {
    let cli = Cli::parse();
    if let Err(error) = img2ascii::run(&cli) {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}
