//! The home server's status pages: requests for the family, and streams,
//! downloads and health for whoever looks after it.

mod app;
mod auth;
mod icons;
mod parts;
mod words;

#[tokio::main]
async fn main() {
    let config = collect::Config::from_env().unwrap_or_else(|error| {
        eprintln!("status: {error}");
        std::process::exit(1);
    });
    let collector = collect::Collector::start(config);
    // HOST and PORT say where
    topcoat::start(app::router(collector)).await.unwrap();
}
