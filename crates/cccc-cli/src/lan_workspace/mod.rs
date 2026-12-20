mod activity;
mod client;
mod files;
#[cfg(all(test, not(windows)))]
mod git_layer;
mod host;
pub(crate) mod join;
#[cfg(not(windows))]
mod layer;
#[cfg(windows)]
#[path = "git_layer.rs"]
mod layer;
mod protocol;
mod review;
pub(crate) use client::Args;

use cccc_core::HomeLayout;
use serde_json::{Value, json};

pub(crate) async fn run(home: HomeLayout, args: Args) -> anyhow::Result<()> {
    tokio::select! {
        result=client::run(home,args)=>result,
        _=host::parent_closed()=>Ok(()),
    }
}

pub(crate) fn web_action(home: HomeLayout, body: Value) -> cccc_web::WorkspaceReply {
    Box::pin(async move {
        let result = match body["action"].as_str().unwrap_or("") {
            "join" => join::web(home, body).await,
            "endpoint" => Ok(json!(
                host::endpoint(&home, body["group_id"].as_str().unwrap_or("")).await
            )),
            "workspace_review" | "workspace_publish" => review::handle(home, body).await,
            _ => host::handle(home, body).await,
        };
        result.map_err(|e| format!("{e:#}"))
    })
}
