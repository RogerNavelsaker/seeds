use clap::Parser;

#[derive(Parser)]
#[command(name = "sd", about = "Git-native issue tracker with libsql index over JSONL")]
struct Cli {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    Ok(())
}
