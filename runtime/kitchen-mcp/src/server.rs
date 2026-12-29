//! The MCP side: tools that something else has ([`Tools`]), listed and called over a byte stream.
//! No key, no model and no window is involved here.

use std::pin::Pin;
use std::sync::Arc;

use kitchen_client::Cancel;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt as _};
use serde_json::{Map, Value};

/// A tool, as an agent is told of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolInfo {
    /// Its name ([`tool_name`]).
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it does.
    pub description: String,
    /// The JSON Schema of its arguments (an empty object schema when it takes none).
    pub schema: Value,
    /// Whether it only reads.
    pub read_only: bool,
    /// Whether it may destroy something, when that is known; a client takes a tool that says
    /// nothing, and does not only read, as one that may.
    pub destructive: Option<bool>,
}

/// The tool name of `id`: what MCP clients accept (`^[a-zA-Z0-9_-]{1,64}$`, room left for a
/// client's own prefix such as `mcp_<server>_`): every other character becomes `_`
/// (`hist.find_cells` → `hist_find_cells`).
pub fn tool_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(48).collect()
}

/// Why a call has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The tool refused it, or could not: the agent reads why and tries something else.
    Refused(String),
    /// Nobody is there to answer any more.
    Gone(String),
}

/// An answer on its way.
pub type Answering = Pin<Box<dyn Future<Output = Result<Value, Failed>> + Send>>;

/// What has the tools: a runtime ([`crate::RuntimeTools`]), an app's commands (kitchen-chat).
pub trait Tools: Send + Sync + 'static {
    /// The tools, in the order an agent is told of them.
    fn tools(&self) -> Vec<ToolInfo>;

    /// Calls `name` with `arguments` (null when the agent gave none). `cancel`: the agent no longer
    /// wants the answer.
    fn call(&self, name: String, arguments: Value, cancel: Cancel) -> Answering;
}

/// What an MCP transport serves. Cheap to clone.
#[derive(Clone)]
pub struct McpServer {
    name: String,
    version: String,
    instructions: String,
    tools: Arc<dyn Tools>,
}

impl McpServer {
    /// `tools` served under `name` and `version`; `instructions`: what an agent is told first.
    pub fn new(
        name: impl Into<String>,
        version: impl Into<String>,
        instructions: impl Into<String>,
        tools: Arc<dyn Tools>,
    ) -> Self {
        Self { name: name.into(), version: version.into(), instructions: instructions.into(), tools }
    }
}

fn listed(tool: ToolInfo) -> Tool {
    let schema = match tool.schema {
        Value::Object(schema) => schema,
        _ => Map::new(),
    };
    let mut annotations = ToolAnnotations::new().read_only(tool.read_only);
    if let Some(destructive) = tool.destructive {
        annotations = annotations.destructive(destructive);
    }
    let mut listed = Tool::new(tool.name, tool.description, Arc::new(schema));
    listed.title = Some(tool.title);
    listed.annotations = Some(annotations);
    listed
}

/// `answer` as an agent gets it: text, the same as structured content, and an image it holds
/// (`{"image": {"data": base64, "mime_type": …}}`) as an image.
fn answered(mut answer: Value) -> CallToolResult {
    let image = answer.get("image").and_then(|i| {
        let data = i.get("data")?.as_str()?.to_string();
        let mime = i.get("mime_type").and_then(Value::as_str).unwrap_or("image/png").to_string();
        Some(ContentBlock::image(data, mime))
    });
    if let (Some(_), Some(fields)) = (&image, answer.as_object_mut()) {
        fields.remove("image");
    }
    let mut content = vec![ContentBlock::text(serde_json::to_string_pretty(&answer).unwrap_or_default())];
    content.extend(image);
    let mut result = CallToolResult::success(content);
    result.structured_content = Some(answer);
    result
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(self.name.clone(), self.version.clone()))
            .with_instructions(self.instructions.clone())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.tools().into_iter().map(listed).collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.map(Value::Object).unwrap_or(Value::Null);
        let cancel = Cancel::default();
        let mut answer = self.tools.call(request.name.to_string(), arguments, cancel.clone());
        let answer = tokio::select! {
            answer = &mut answer => answer,
            () = context.ct.cancelled() => {
                cancel.cancel();
                answer.await
            }
        };
        match answer {
            Ok(answer) => Ok(answered(answer).into()),
            Err(Failed::Refused(why)) => Ok(CallToolResult::error(vec![ContentBlock::text(why)]).into()),
            Err(Failed::Gone(why)) => Err(ErrorData::internal_error(why, None)),
        }
    }
}

/// Serves `server` over a byte stream until the client goes away.
pub async fn serve_io<R, W>(server: McpServer, read: R, write: W) -> Result<(), String>
where
    R: tokio::io::AsyncRead + Send + Unpin + 'static,
    W: tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let service = server.serve((read, write)).await.map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Serves `server` over this program's stdin and stdout (a program an agent starts).
pub async fn serve_stdio(server: McpServer) -> Result<(), String> {
    serve_io(server, tokio::io::stdin(), tokio::io::stdout()).await
}
