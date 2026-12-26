//! API emulator: CRUD over an in-memory SQLite database, one isolated world per flow.
//!
//! Each worker owns an origin (`w3.localhost`). Before a flow the runner swaps in a fresh
//! `World`. A request keeps the world it arrived in, so late work cannot leak into the next flow.
use crate::spec::{AppConfig, Case, Spec};
use anyhow::{Context, Result, anyhow};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, backup::Backup, types::ValueRef};
use serde_json::{Map, Value, json};
use tokio::net::TcpListener;
use std::{
    collections::HashMap,
    future::IntoFuture,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};

const DRIVER: &str = include_str!("driver.js");

pub struct World {
    db: Mutex<Connection>,
    case: Case,
}

pub struct Emulator {
    app: AppConfig,
    root: PathBuf,
    templates: HashMap<String, Mutex<Connection>>,
    worlds: RwLock<HashMap<String, Arc<World>>>,
    files: RwLock<HashMap<String, Bytes>>,
}

/// Stops listening when dropped.
pub struct Server {
    pub port: u16,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Emulator {
    pub fn new(spec: &Spec) -> Result<Arc<Self>> {
        let mut templates = HashMap::new();
        for (name, sql) in &spec.datasets {
            let db = Connection::open_in_memory()?;
            db.execute_batch(&spec.schema).context("schema")?;
            db.execute_batch(sql).with_context(|| format!("dataset {name}"))?;
            templates.insert(name.clone(), Mutex::new(db));
        }
        Ok(Arc::new(Self {
            app: spec.app.clone(),
            root: std::env::var_os("TUNNER_DIST").map_or_else(|| spec.dir.join(&spec.app.dist), PathBuf::from),
            templates,
            worlds: RwLock::default(),
            files: RwLock::default(),
        }))
    }

    /// Give `host` a new world for `case`, copied from the dataset template.
    pub fn reset(&self, host: &str, case: &Case) -> Result<()> {
        let dataset = case.dims.get("data").map_or("default", String::as_str);
        let template = self
            .templates
            .get(dataset)
            .ok_or_else(|| anyhow!("no dataset named {dataset}"))?;
        let mut db = Connection::open_in_memory()?;
        {
            let source = template.lock().unwrap();
            Backup::new(&source, &mut db)?.step(-1)?;
        }
        let world = Arc::new(World { db: Mutex::new(db), case: case.clone() });
        self.worlds.write().unwrap().insert(host.to_owned(), world);
        Ok(())
    }

    pub async fn serve(self: Arc<Self>, port: u16) -> Result<Server> {
        let (listener, second) = listen(port).await?;
        let port = listener.local_addr()?.port();
        let router = Router::new().fallback(handle).with_state(self);
        let task = tokio::spawn(async move {
            let first = axum::serve(listener, router.clone());
            match second {
                Some(second) => {
                    let _ = tokio::join!(first.into_future(), axum::serve(second, router).into_future());
                }
                None => {
                    let _ = first.await;
                }
            }
        });
        Ok(Server { port, task })
    }

    fn page(&self, path: &str, world: &World) -> Response {
        let name = path.trim_start_matches('/');
        let asset = name.contains('.') && !name.contains("..");
        let name = if asset { name } else { "index.html" };
        let cached = self.files.read().unwrap().get(name).cloned();
        let bytes = match cached {
            Some(bytes) => bytes,
            None => match std::fs::read(self.root.join(name)) {
                Ok(data) => {
                    let bytes = Bytes::from(data);
                    self.files.write().unwrap().insert(name.to_owned(), bytes.clone());
                    bytes
                }
                Err(_) => return problem(StatusCode::NOT_FOUND, "no such file"),
            },
        };
        let kind = match name.rsplit('.').next() {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("svg") => "image/svg+xml",
            Some("json") => "application/json",
            Some("woff2") => "font/woff2",
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            Some("woff") => "font/woff",
            _ => "application/octet-stream",
        };
        if name == "index.html" {
            let html = String::from_utf8_lossy(&bytes);
            let boot = format!(
                "<script>window.__tunnerFlow={};window.__tunnerNow={}</script><script>{DRIVER}</script>",
                world.case.serial,
                json!(self.app.now)
            );
            let html = html.replacen("<head>", &format!("<head>{boot}"), 1);
            return ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-store")], html)
                .into_response();
        }
        ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "max-age=3600")], bytes)
            .into_response()
    }

    fn api(&self, world: &World, method: &Method, path: &str, body: &[u8]) -> Response {
        let mut parts = path.trim_start_matches("/api/").splitn(2, '/');
        let (table, id) = (parts.next().unwrap_or(""), parts.next());
        if table == "me" {
            return axum::Json(json!(world.case.dims)).into_response();
        }
        if self.app.chat.as_ref().is_some_and(|c| c.path == path) {
            return self.chat(body);
        }
        match self.crud(world, method, table, id, body) {
            Ok(response) => response,
            Err(e) => problem(StatusCode::BAD_REQUEST, &e.to_string()),
        }
    }

    fn crud(
        &self, world: &World, method: &Method, table: &str, id: Option<&str>, body: &[u8],
    ) -> Result<Response> {
        let Some(rules) = self.app.tables.get(table) else {
            return Ok(problem(StatusCode::NOT_FOUND, "No such resource"));
        };
        let action = match *method {
            Method::GET => "read",
            Method::POST => "create",
            Method::PATCH => "update",
            Method::DELETE => "delete",
            _ => return Ok(problem(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed")),
        };
        if let Some(allowed) = rules.allow.get(action)
            && !allowed.matches(&world.case.dims)
        {
            return Ok(problem(StatusCode::FORBIDDEN, "You don't have permission to do that"));
        }
        let db = world.db.lock().unwrap();
        let one = |id: &str| -> Result<Option<Value>> {
            Ok(query(&db, &format!("SELECT * FROM {table} WHERE id = ?1"), &[json!(id)])?.pop())
        };
        if let Some(id) = id
            && one(id)?.is_none()
        {
            return Ok(problem(StatusCode::NOT_FOUND, "Not found"));
        }
        Ok(match (action, id) {
            ("read", None) => {
                axum::Json(query(&db, &format!("SELECT * FROM {table} ORDER BY id"), &[])?)
                    .into_response()
            }
            ("read", Some(id)) => axum::Json(one(id)?).into_response(),
            ("create", None) => {
                if let Some(limit) = rules.limit.iter().find(|l| l.when.matches(&world.case.dims)) {
                    let sql = format!("SELECT count(*) FROM {table}");
                    let count: u32 = db.query_row(&sql, [], |r| r.get(0))?;
                    if u64::from(count) >= limit.max {
                        let text = "Your plan's limit is reached";
                        return Ok(problem(StatusCode::PAYMENT_REQUIRED, text));
                    }
                }
                let fields = fields(body)?;
                let names: Vec<_> = fields.keys().map(|k| format!("\"{k}\"")).collect();
                let marks: Vec<_> = (1..=fields.len()).map(|i| format!("?{i}")).collect();
                let sql = format!(
                    "INSERT INTO {table} ({}) VALUES ({})", names.join(","), marks.join(",")
                );
                let values: Vec<_> = fields.into_values().collect();
                execute(&db, &sql, &values)?;
                let created = one(&db.last_insert_rowid().to_string())?;
                (StatusCode::CREATED, axum::Json(created)).into_response()
            }
            ("update", Some(id)) => {
                let fields = fields(body)?;
                let sets: Vec<_> =
                    fields.keys().enumerate().map(|(i, k)| format!("\"{k}\" = ?{}", i + 1)).collect();
                let sql =
                    format!("UPDATE {table} SET {} WHERE id = ?{}", sets.join(","), sets.len() + 1);
                let mut values: Vec<_> = fields.into_values().collect();
                values.push(json!(id));
                execute(&db, &sql, &values)?;
                axum::Json(one(id)?).into_response()
            }
            ("delete", Some(id)) => {
                execute(&db, &format!("DELETE FROM {table} WHERE id = ?1"), &[json!(id)])?;
                StatusCode::NO_CONTENT.into_response()
            }
            _ => problem(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed"),
        })
    }

    /// Scripted AI reply, streamed as server-sent events one word at a time.
    fn chat(&self, body: &[u8]) -> Response {
        let chat = self.app.chat.as_ref().expect("checked by the caller");
        let request: Value = serde_json::from_slice(body).unwrap_or_default();
        let message = request["message"].as_str().unwrap_or("").to_lowercase();
        let reply = chat.replies.iter().find(|r| message.contains(&r.contains.to_lowercase()));
        let text = reply.map_or(chat.default.as_str(), |r| r.reply.as_str()).to_owned();
        let mut events: Vec<String> = text
            .split_inclusive(' ')
            .map(|word| format!("data: {}\n\n", json!({ "delta": word })))
            .collect();
        events.push("data: [DONE]\n\n".into());
        let stream = futures_util::stream::iter(events.into_iter().map(Ok::<_, std::io::Error>));
        ([(header::CONTENT_TYPE, "text/event-stream")], Body::from_stream(stream)).into_response()
    }
}

/// `localhost` can mean 127.0.0.1 or ::1. Hold both, or another program's page could answer.
async fn listen(port: u16) -> Result<(TcpListener, Option<TcpListener>)> {
    for _ in 0..20 {
        let first = TcpListener::bind(("127.0.0.1", port)).await;
        let first = first.with_context(|| format!("port {port} is not available"))?;
        match TcpListener::bind(("::1", first.local_addr()?.port())).await {
            Ok(second) => return Ok((first, Some(second))),
            Err(e) if e.kind() == std::io::ErrorKind::AddrNotAvailable => return Ok((first, None)),
            Err(_) if port == 0 => {}
            Err(e) => return Err(e).with_context(|| format!("another program uses port {port}")),
        }
    }
    Err(anyhow!("found no free port"))
}

async fn handle(
    State(emulator): State<Arc<Emulator>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes,
) -> Response {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    let world = emulator.worlds.read().unwrap().get(host).cloned();
    let Some(world) = world else {
        return problem(StatusCode::NOT_FOUND, "no world for this host");
    };
    if let Some(status) = world.case.faults.get(&format!("{method} {}", uri.path())) {
        let status = StatusCode::from_u16(*status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        return problem(status, "Injected failure");
    }
    let accept = headers.get(header::ACCEPT).and_then(|a| a.to_str().ok()).unwrap_or("");
    let file = uri.path().rsplit('/').next().is_some_and(|name| name.contains('.'));
    match uri.path() {
        "/__tunner/sql" => {
            let sql = String::from_utf8_lossy(&body);
            match query(&world.db.lock().unwrap(), &sql, &[]) {
                Ok(rows) => axum::Json(rows).into_response(),
                Err(e) => problem(StatusCode::BAD_REQUEST, &e.to_string()),
            }
        }
        path if path.starts_with("/api/") => emulator.api(&world, &method, path, &body),
        // Only a page load gets the app. A call to an API nobody emulates must not look like success.
        path if method == Method::GET && (file || accept.contains("text/html")) => {
            emulator.page(path, &world)
        }
        path => problem(StatusCode::NOT_FOUND, &format!("{method} {path} is not emulated")),
    }
}

fn problem(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(json!({ "error": message }))).into_response()
}

/// Column names go into SQL text, so only plain identifiers are accepted.
fn fields(body: &[u8]) -> Result<Map<String, Value>> {
    let fields: Map<String, Value> = serde_json::from_slice(body).context("body must be an object")?;
    let plain = |k: &String| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if fields.is_empty() || !fields.keys().all(plain) {
        return Err(anyhow!("invalid fields"));
    }
    Ok(fields)
}

fn bind(values: &[Value]) -> Vec<rusqlite::types::Value> {
    use rusqlite::types::Value as Sql;
    let one = |v: &Value| match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0)), Sql::Integer),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    };
    values.iter().map(one).collect()
}

fn execute(db: &Connection, sql: &str, values: &[Value]) -> Result<usize> {
    Ok(db.execute(sql, rusqlite::params_from_iter(bind(values)))?)
}

fn query(db: &Connection, sql: &str, values: &[Value]) -> Result<Vec<Value>> {
    let mut statement = db.prepare(sql)?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut rows = statement.query(rusqlite::params_from_iter(bind(values)))?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let mut object = Map::new();
        for (i, name) in names.iter().enumerate() {
            let value = match row.get_ref(i)? {
                ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
            };
            object.insert(name.clone(), value);
        }
        out.push(Value::Object(object));
    }
    Ok(out)
}
