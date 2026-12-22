//! Connects to an MCP server over stdio and lists the tools it offers to the harness.
//!
//! ```text
//! cargo run -p sendril-mcp --example list_tools -- npx -y @modelcontextprotocol/server-everything
//! ```

use std::sync::Arc;

use sendril_agent::{SourceRegistry, ToolRegistry};
use sendril_mcp::{
    Policy, SourceStatus, StdioConfig, StdioTransport, Transport, TransportFactory, spawn_source,
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut words = std::env::args().skip(1);
    let Some(command) = words.next() else {
        eprintln!("usage: list_tools <command> [args...]");
        return;
    };
    let config = StdioConfig {
        command,
        args: words.collect(),
        env: Vec::new(),
        cwd: None,
    };
    // A fresh transport for every connection attempt.
    let factory: TransportFactory = Arc::new(move || {
        let config = config.clone();
        Box::pin(async move { Ok(Arc::new(StdioTransport::spawn(&config)?) as Arc<dyn Transport>) })
    });
    let sources = Arc::new(SourceRegistry::new());
    let handle = spawn_source(
        "server",
        false,
        factory,
        Arc::clone(&sources),
        Policy::default(),
    );
    let mut status = handle.watch();
    let settled = status
        .wait_for(|status| {
            matches!(
                status,
                SourceStatus::Connected { .. } | SourceStatus::Unavailable { .. }
            )
        })
        .await
        .map(|status| status.clone());
    match settled {
        Ok(SourceStatus::Connected { .. }) => {
            let mut registry = ToolRegistry::<()>::new();
            sources.install(&mut registry);
            println!("{}", registry.prompt_section());
        }
        other => eprintln!("could not connect: {other:?}"),
    }
    handle.shutdown().await;
}
