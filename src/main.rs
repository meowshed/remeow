use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    match remeow::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("remeow: {error}");
            ExitCode::FAILURE
        }
    }
}
