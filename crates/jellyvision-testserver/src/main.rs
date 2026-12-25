//! `cargo run -p jellyvision-testserver`: something to sign in to without owning a server.

fn main() {
    let port = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(8097);
    let server = jellyvision_testserver::Server::start(port, 1200).expect("the port is free");
    println!("A made-up Jellyfin server is at {}", server.address());
    println!("Sign in as \"demo\" with the password \"demo\". Quick Connect approves itself.");
    loop {
        std::thread::park();
    }
}
