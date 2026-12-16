use super::common::{call, print};
use crate::args::SharedAction;
use anyhow::Result;
use cccc_client::DaemonClient;
use serde_json::json;

pub async fn run(client: &DaemonClient, action: SharedAction) -> Result<()> {
    let (op, mut args) = match action {
        SharedAction::Status { group_id } => ("shared_group_status", json!({"group_id": group_id})),
        SharedAction::Share { group_id, name } => (
            "shared_group_share",
            json!({"group_id": group_id, "name": name}),
        ),
        SharedAction::Invite {
            group_id,
            expires_in,
            max_uses,
        } => (
            "shared_group_key_create",
            json!({"group_id": group_id, "expires_in_seconds": expires_in, "max_uses": max_uses}),
        ),
        SharedAction::Keys { group_id } => ("shared_group_key_list", json!({"group_id": group_id})),
        SharedAction::Revoke { group_id, key_id } => (
            "shared_group_key_revoke",
            json!({"group_id": group_id, "key_id": key_id}),
        ),
        SharedAction::Join { name, path } => {
            use tokio::io::AsyncReadExt;
            let mut input = String::new();
            tokio::io::stdin()
                .take(4097)
                .read_to_string(&mut input)
                .await?;
            anyhow::ensure!(input.len() <= 4096, "The key is too large");
            (
                "shared_group_join",
                json!({"key": input.trim(), "name": name, "path": path}),
            )
        }
        SharedAction::CancelJoin { group_id } => {
            ("shared_group_join_cancel", json!({"group_id": group_id}))
        }
        SharedAction::Leave { group_id } => ("shared_group_leave", json!({"group_id": group_id})),
        SharedAction::Remove { group_id, handle } => (
            "shared_group_remove_member",
            json!({"group_id": group_id, "handle": handle}),
        ),
        SharedAction::Dissolve { group_id } => {
            ("shared_group_dissolve", json!({"group_id": group_id}))
        }
    };
    args["by"] = json!("user");
    print(call(client, op, args).await?)
}
