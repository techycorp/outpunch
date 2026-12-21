use clap::CommandFactory;

use super::Args;

/// The default clap declares for an argument, read from the command, not from a parse,
/// so OUTPUNCH_* variables in the environment cannot change it.
fn declared_default(id: &str) -> String {
    let command = Args::command();
    let arg = command
        .get_arguments()
        .find(|arg| arg.get_id() == id)
        .unwrap_or_else(|| panic!("no argument {id}"));
    arg.get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn cli_defaults_match_the_client_config_defaults() {
    assert_eq!(declared_default("server_url"), "ws://localhost:3000/ws");
    assert_eq!(declared_default("forward_to"), "http://localhost:8080");
    assert_eq!(declared_default("reconnect_delay"), "5");
    assert_eq!(declared_default("ping_interval"), "30");
    assert_eq!(declared_default("idle_timeout"), "75");
}
