//! The project documents over HTTP (TCK-k59a, SPEC §7 "Documents"): three
//! reads over [`crate::docs`], which owns the rule of what may be read.
//!
//! A project's mutex is held only to copy its root and task dir: git and
//! the file reads run without it, so a slow disk never blocks the board.

use std::path::PathBuf;

use axum::extract::Request;
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde_json::{json, Map, Value};

use super::api::{
    bytes_response, error_response, output_response, parse_query, FileBytes, ProjectPath,
    SharedProject,
};
use crate::assets::detect_mime;
use crate::docs::{self, DocFile, Documents};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::model::AssetKind;

/// The largest markdown that travels as text; a larger one is a file to
/// download or look at as source.
const CONTENT_MAX_BYTES: usize = 1024 * 1024;

/// `GET /api/projects/{code}/docs` — `{available, reason?, task_dir,
/// files: [{path, title, size, stamp, excluded}]}`, sorted by path.
pub(super) async fn list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let known = parse_query(request.uri()).and_then(|query| query.known(&[]));
    if let Err(err) = known {
        return error_response(err);
    }
    let listed = without_lock(project, |root, task_dir| {
        let rel = task_dir.strip_prefix(&root).unwrap_or(&task_dir);
        let rel = rel.to_string_lossy().replace('\\', "/");
        Ok((docs::list(&root, &task_dir)?, rel))
    })
    .await;
    let (documents, task_dir) = match listed {
        Ok(listed) => listed,
        Err(err) => return error_response(err),
    };
    let data = match documents {
        Documents::Listed(files) => {
            json!({ "available": true, "task_dir": task_dir, "files": files })
        }
        Documents::Unavailable(reason) => json!({
            "available": false,
            "reason": reason,
            "task_dir": task_dir,
            "files": [],
        }),
    };
    output_response(&Output::new("", data))
}

/// `GET /api/projects/{code}/docs/file?path=` — `{path, title, kind, mime,
/// size, stamp, hash, content?}`; `content` only for UTF-8 markdown up to
/// 1 MiB.
pub(super) async fn file(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let path = parse_query(request.uri()).and_then(|query| {
        query.known(&["path"])?;
        required(query.one("path")?)
    });
    let path = match path {
        Ok(path) => path,
        Err(err) => return error_response(err),
    };
    match read(project, path).await {
        Ok(file) => output_response(&Output::new("", describe(file))),
        Err(err) => error_response(err),
    }
}

/// `GET /api/projects/{code}/docs/raw?path=` (`&download=1`, `&remote=1`) —
/// the bytes, under the rules of the asset byte routes.
pub(super) async fn raw(
    ProjectPath(project): ProjectPath,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let asked = parse_query(&uri).and_then(|query| {
        query.known(&["path", "download", "remote"])?;
        let on = |value: Option<String>| value.as_deref() == Some("1");
        Ok((
            required(query.one("path")?)?,
            on(query.one("download")?),
            on(query.one("remote")?),
        ))
    });
    let (path, download, remote) = match asked {
        Ok(asked) => asked,
        Err(err) => return error_response(err),
    };
    match read(project, path).await {
        Ok(file) => {
            let mime = detect_mime(file.name(), &file.bytes);
            let served = FileBytes {
                kind: AssetKind::from_mime(mime),
                mime: mime.to_string(),
                filename: file.name().to_string(),
                sha256: file_hash(&file.bytes),
                bytes: file.bytes,
            };
            bytes_response(&headers, served, download, remote)
        }
        Err(err) => error_response(err),
    }
}

fn required(path: Option<String>) -> Result<String, TicketError> {
    path.ok_or_else(|| TicketError::new(ErrorKind::Invalid, "`path` is required"))
}

fn describe(file: DocFile) -> Value {
    let mime = detect_mime(file.name(), &file.bytes);
    let markdown = docs::is_markdown(&file.path);
    let mut data = Map::new();
    data.insert("kind".into(), json!(AssetKind::from_mime(mime)));
    data.insert("mime".into(), json!(mime));
    data.insert("size".into(), json!(file.bytes.len()));
    data.insert("stamp".into(), json!(file.stamp));
    data.insert("hash".into(), json!(file_hash(&file.bytes)));
    let title = markdown.then(|| docs::title_of(&file.bytes)).flatten();
    data.insert("title".into(), json!(title));
    data.insert("path".into(), json!(file.path));
    if markdown && file.bytes.len() <= CONTENT_MAX_BYTES {
        if let Ok(content) = String::from_utf8(file.bytes) {
            data.insert("content".into(), json!(content));
        }
    }
    Value::Object(data)
}

async fn read(project: SharedProject, path: String) -> Result<DocFile, TicketError> {
    without_lock(project, move |root, task_dir| {
        docs::read(&root, &task_dir, &path)
    })
    .await
}

/// Run `f` with the project's root and task dir on the blocking pool, after
/// its mutex was let go.
async fn without_lock<T, F>(project: SharedProject, f: F) -> Result<T, TicketError>
where
    F: FnOnce(PathBuf, PathBuf) -> Result<T, TicketError> + Send + 'static,
    T: Send + 'static,
{
    let job = tokio::task::spawn_blocking(move || {
        let (root, task_dir) = {
            let resolved = project
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (resolved.root.clone(), resolved.task_dir.clone())
        };
        f(root, task_dir)
    });
    job.await.unwrap_or_else(|join| {
        Err(TicketError::new(
            ErrorKind::Io,
            format!("the request worker failed: {join}"),
        ))
    })
}
