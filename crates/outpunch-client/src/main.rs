use std::time::Duration;

use clap::Parser;
use outpunch_client::ClientConfig;

#[derive(Parser)]
#[command(name = "outpunch-client", about = "Outpunch tunnel client")]
struct Args {
    /// WebSocket URL of the outpunch server
    #[arg(long, env = "OUTPUNCH_SERVER_URL", default_value_t = ClientConfig::default().server_url)]
    server_url: String,

    /// Shared secret for authentication
    #[arg(long, env = "OUTPUNCH_SECRET")]
    secret: String,

    /// Service name to register for
    #[arg(long, env = "OUTPUNCH_SERVICE")]
    service: String,

    /// Local URL to forward requests to
    #[arg(long, env = "OUTPUNCH_FORWARD_TO", default_value_t = ClientConfig::default().forward_to)]
    forward_to: String,

    /// Seconds to wait before reconnecting
    #[arg(long, env = "OUTPUNCH_RECONNECT_DELAY", default_value_t = ClientConfig::default().reconnect_delay.as_secs())]
    reconnect_delay: u64,

    /// Seconds between WebSocket pings to the server
    #[arg(long, env = "OUTPUNCH_PING_INTERVAL", default_value_t = ClientConfig::default().ping_interval.as_secs())]
    ping_interval: u64,

    /// Seconds without any message from the server before reconnecting; also the limit on
    /// connecting and on authenticating
    #[arg(long, env = "OUTPUNCH_IDLE_TIMEOUT", default_value_t = ClientConfig::default().idle_timeout.as_secs())]
    idle_timeout: u64,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    outpunch_client::init_stderr_logging("info");
    tracing::info!(
        server = %args.server_url.split('?').next().unwrap_or(&args.server_url),
        service = %args.service,
        forward_to = %args.forward_to,
        "starting"
    );

    let config = ClientConfig {
        server_url: args.server_url,
        secret: args.secret,
        service: args.service,
        forward_to: args.forward_to,
        reconnect_delay: Duration::from_secs(args.reconnect_delay),
        ping_interval: Duration::from_secs(args.ping_interval),
        idle_timeout: Duration::from_secs(args.idle_timeout),
        ..ClientConfig::default()
    };

    outpunch_client::run(&config).await;
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
