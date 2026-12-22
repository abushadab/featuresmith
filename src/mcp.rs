//! The stdio MCP server of one agent.

use std::sync::Arc;

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::ServerInitializeError;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServiceExt};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::render::VERSION;
use crate::tools::{self, Project};

fn instructions(agent: &str, project: &str) -> String {
    let text = match agent {
        "build" => {
            "Manage build workitem chats, write planner, implementation engineer and \
             investigator assignments, hand finished work to the spec agent, and check native \
             subagent context for {project}."
        }
        "lead" => {
            "Manage lead intent chats, write discovery, intent-writer and review \
             assignments, hand approved intents to the spec agent, and check Claude subagent \
             context for {project}."
        }
        _ => {
            "Manage specflow chats and assignments, hand reviewed single specs to \
             the build agent, and check Claude subagent context for {project}."
        }
    };
    text.replace("{project}", project)
}

struct Server {
    agent: &'static str,
    project: Arc<Project>,
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                format!("featuresmith-{}", self.agent),
                VERSION,
            ))
            .with_instructions(instructions(self.agent, &self.project.config.project_name))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        let tools: std::result::Result<Vec<Tool>, _> = tools::list(self.agent)
            .into_iter()
            .map(serde_json::from_value)
            .collect();
        let tools = tools.map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let (agent, project) = (self.agent, Arc::clone(&self.project));
        // Tools wait for file locks, so they run off the protocol thread.
        let reply = tokio::task::spawn_blocking(move || {
            let arguments = request.arguments.unwrap_or_default();
            tools::call(&project, agent, &request.name, &arguments)
        })
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let content = vec![ContentBlock::text(reply.text)];
        let mut result = if reply.is_error {
            CallToolResult::error(content)
        } else {
            CallToolResult::success(content)
        };
        result.structured_content = reply.structured;
        Ok(result.into())
    }
}

/// Serve until the client closes stdin.
pub fn serve(agent: &'static str, config: Config) -> Result<()> {
    let server = Server {
        agent,
        project: Arc::new(Project::new(config)),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time() // the library times out while it closes
        .build()
        .map_err(|e| Error::new(format!("Cannot start the server: {e}")))?;
    runtime.block_on(async {
        let service = match server.serve(rmcp::transport::io::stdio()).await {
            Ok(service) => service,
            // The client left before it said anything.
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(e) => return Err(Error::new(format!("MCP handshake failed: {e}"))),
        };
        service
            .waiting()
            .await
            .map_err(|e| Error::new(e.to_string()))?;
        Ok(())
    })
}
