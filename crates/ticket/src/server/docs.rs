//! The project documents over HTTP (TCK-k59a, SPEC §7 "Documents"): three
//! reads and two writes (TCK-pk5y, TCK-xrwq) over [`crate::docs`], which owns
//! the rule of what may be read and written, and the comments on the
//! documents (TCK-qg4r, [`crate::doc_comments`]).
//!
//! A project's mutex is held only to copy what says where things are, and to
//! write a comment, which reads no document: git, and the reads and writes
//! of files run without it, so a slow disk never blocks the board.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Request};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::api::{
    bytes_response, error_response, output_response, parse_query, read_body, require_empty_body,
    run_core, strict_json, CommentChange, FileBytes, ProjectPath, SharedProject,
};
use crate::assets::detect_mime;
use crate::doc_comment_log::DocComment;
use crate::doc_comments::{self, Located, Places, Status};
use crate::docs::{self, DocFile, Documents, DOC_TEXT_MAX_BYTES};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{canonicalize_document, file_hash};
use crate::model::AssetKind;
use crate::project::resolution::ResolvedProject;

/// `GET /api/projects/{code}/docs` — `{available, reason?, task_dir,
/// files: [{path, title, size, stamp, excluded}], comments: {path: open},
/// comments_error?}`, sorted by path.
pub(super) async fn list(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let known = parse_query(request.uri()).and_then(|query| query.known(&[]));
    if let Err(err) = known {
        return error_response(err);
    }
    let listed = without_lock(project, |root, task_dir, places| {
        let rel = task_dir.strip_prefix(&root).unwrap_or(&task_dir);
        let rel = rel.to_string_lossy().replace('\\', "/");
        Ok((
            docs::list(&root, &task_dir)?,
            rel,
            places.and_then(|places| doc_comments::open_counts(&places)),
        ))
    })
    .await;
    let (documents, task_dir, counts) = match listed {
        Ok(listed) => listed,
        Err(err) => return error_response(err),
    };
    let mut data = match documents {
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
    // The documents are there without their comments.
    put_comments(&mut data, counts.map(|counts| json!(counts)), json!({}));
    output_response(&Output::new("", data))
}

/// `GET /api/projects/{code}/docs/file?path=` (`&from=`, the document the
/// request comes from) — `{path, title, kind, mime, size, stamp, hash,
/// content?, edit_refused?, ignored_links?, comments?, comments_error?,
/// linked_from?}`; `content` (the canonical text, what positions are in) only
/// for UTF-8 markdown up to 1 MiB, `edit_refused` (why [`save`] would refuse)
/// and `ignored_links` (what it opens though git ignores it) with it,
/// `comments` for all markdown, located in what is answered. A file that git
/// ignores has `linked_from` and none of these, markdown too.
pub(super) async fn file(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let asked = parse_query(request.uri()).and_then(|query| {
        query.known(&["path", "from"])?;
        Ok((required(query.one("path")?)?, query.one("from")?))
    });
    let (path, from) = match asked {
        Ok(asked) => asked,
        Err(err) => return error_response(err),
    };
    let described = without_lock(project, move |root, task_dir, places| {
        let file = docs::read_from(&root, &task_dir, &path, from.as_deref())?;
        Ok(with_comments(&root, &task_dir, file, places))
    })
    .await;
    match described {
        Ok(data) => output_response(&Output::new("", data)),
        Err(err) => error_response(err),
    }
}

/// `PUT /api/projects/{code}/docs/file` — `{path, hash, content}`, where
/// `hash` is that of the file `content` was made from. Answers [`file`]'s
/// data, of what is there now.
pub(super) async fn save(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let body = match read_body(request).await {
        Ok(bytes) => strict_json::<Save>(&bytes, "the document body"),
        Err(err) => Err(err),
    };
    let Save {
        path,
        hash,
        content,
    } = match body {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let saved = without_lock(project, move |root, task_dir, places| {
        let file = docs::write(&root, &task_dir, &path, &hash, &content)?;
        Ok(with_comments(&root, &task_dir, file, places))
    })
    .await;
    match saved {
        Ok(data) => output_response(&Output::new("", data)),
        Err(err) => error_response(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    path: String,
    hash: String,
    content: String,
}

/// `POST /api/projects/{code}/docs/file` — `{path, content}`: a document
/// where there is none. Answers [`file`]'s data.
pub(super) async fn create(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let body = match read_body(request).await {
        Ok(bytes) => strict_json::<Create>(&bytes, "the document body"),
        Err(err) => Err(err),
    };
    let Create { path, content } = match body {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let created = without_lock(project, move |root, task_dir, places| {
        let file = docs::create(&root, &task_dir, &path, &content)?;
        Ok(with_comments(&root, &task_dir, file, places))
    })
    .await;
    match created {
        Ok(data) => output_response(&Output::new("", data)),
        Err(err) => error_response(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    path: String,
    content: String,
}

/// [`describe`], with the comments on it and what it opens though git ignores
/// it.
fn with_comments(
    root: &Path,
    task_dir: &Path,
    file: DocFile,
    places: Result<Places, TicketError>,
) -> Value {
    let commented = docs::is_markdown(&file.path) && file.linked_from.is_none();
    let comments = commented.then(|| {
        let located = places.and_then(|places| places.on_file(&file))?;
        Ok(located.iter().map(Located::json).collect::<Value>())
    });
    let ignored = docs::ignored_links(root, task_dir, &file);
    let mut data = describe(file);
    if !ignored.is_empty() {
        data["ignored_links"] = json!(ignored);
    }
    if let Some(comments) = comments {
        put_comments(&mut data, comments, json!([]));
    }
    data
}

/// `comments`, or `none` and why they cannot be read.
fn put_comments(data: &mut Value, comments: Result<Value, TicketError>, none: Value) {
    data["comments"] = match comments {
        Ok(comments) => comments,
        Err(err) => {
            data["comments_error"] = json!(err.message);
            none
        }
    };
}

/// `GET /api/projects/{code}/docs/raw?path=` (`&from=` as for [`file`],
/// `&download=1`, `&remote=1`) — the bytes, under the rules of the asset byte
/// routes.
pub(super) async fn raw(
    ProjectPath(project): ProjectPath,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let asked = parse_query(&uri).and_then(|query| {
        query.known(&["path", "from", "download", "remote"])?;
        let on = |value: Option<String>| value.as_deref() == Some("1");
        Ok((
            required(query.one("path")?)?,
            query.one("from")?,
            on(query.one("download")?),
            on(query.one("remote")?),
        ))
    });
    let (path, from, download, remote) = match asked {
        Ok(asked) => asked,
        Err(err) => return error_response(err),
    };
    match read(project, path, from).await {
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
    if let Some(from) = &file.linked_from {
        data.insert("linked_from".into(), json!(from));
    } else if markdown && file.bytes.len() <= DOC_TEXT_MAX_BYTES {
        if let Ok(content) = String::from_utf8(file.bytes) {
            data.insert("content".into(), json!(canonicalize_document(&content)));
            if let Some(why) = file.edit_refused {
                data.insert("edit_refused".into(), json!(why));
            }
        }
    }
    Value::Object(data)
}

async fn read(
    project: SharedProject,
    path: String,
    from: Option<String>,
) -> Result<DocFile, TicketError> {
    without_lock(project, move |root, task_dir, _| {
        docs::read_from(&root, &task_dir, &path, from.as_deref())
    })
    .await
}

// --- comments ------------------------------------------------------------------------

/// `GET /api/projects/{code}/docs/comments` (`?path=`) — open and closed
/// ones: `{rows, total, shown}`.
pub(super) async fn comments(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let path = parse_query(request.uri()).and_then(|query| {
        query.known(&["path"])?;
        query.one("path")
    });
    let path = match path {
        Ok(path) => path,
        Err(err) => return error_response(err),
    };
    let rows = without_lock(project, move |_, _, places| {
        doc_comments::list_at(&places?, path.as_deref(), Status::All, false)
    })
    .await;
    match rows {
        Ok(rows) => output_response(&Output::new("", doc_comments::rows_json(&rows))),
        Err(err) => error_response(err),
    }
}

/// `POST /api/projects/{code}/docs/comments` — `{path, hash, from, to,
/// text}`; `hash` is that of the text the span was selected in.
pub(super) async fn comment_add(ProjectPath(project): ProjectPath, request: Request) -> Response {
    let body = match read_body(request).await {
        Ok(bytes) => strict_json::<CommentAdd>(&bytes, "the comment body"),
        Err(err) => Err(err),
    };
    let body = match body {
        Ok(body) => body,
        Err(err) => return error_response(err),
    };
    let path = body.path;
    let hash = body.hash;
    let document = without_lock(project.clone(), move |_, _, places| {
        let document = places?.document(&path)?;
        document.require_hash(&hash)?;
        Ok(document)
    })
    .await;
    let document = match document {
        Ok(document) => document,
        Err(err) => return error_response(err),
    };
    change(project, move |resolved| {
        doc_comments::add_with(resolved, &document, &body.from, &body.to, &body.text)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentAdd {
    path: String,
    hash: String,
    from: String,
    to: String,
    text: String,
}

/// `PATCH /api/projects/{code}/docs/comments/{cid}` — `{text}` XOR
/// `{status:"open"|"closed"}`.
pub(super) async fn comment_patch(
    ProjectPath(project): ProjectPath,
    UrlPath((_, cid)): UrlPath<(String, String)>,
    request: Request,
) -> Response {
    let asked = match read_body(request).await {
        Ok(bytes) => CommentChange::parse(&bytes),
        Err(err) => Err(err),
    };
    match asked {
        Ok(asked) => {
            change(project, move |resolved| match asked {
                CommentChange::Text(text) => doc_comments::edit_with(resolved, &cid, &text),
                CommentChange::Close => doc_comments::close_with(resolved, &cid, None),
                CommentChange::Reopen => doc_comments::reopen_with(resolved, &cid),
            })
            .await
        }
        Err(err) => error_response(err),
    }
}

/// `DELETE /api/projects/{code}/docs/comments/{cid}` — no body.
pub(super) async fn comment_delete(
    ProjectPath(project): ProjectPath,
    UrlPath((_, cid)): UrlPath<(String, String)>,
    request: Request,
) -> Response {
    let empty = match read_body(request).await {
        Ok(bytes) => require_empty_body(&bytes),
        Err(err) => Err(err),
    };
    if let Err(err) = empty {
        return error_response(err);
    }
    change(project, move |resolved| {
        doc_comments::remove_with(resolved, &cid)
    })
    .await
}

/// Write to a comment; answer its row.
async fn change<F>(project: SharedProject, f: F) -> Response
where
    F: FnOnce(&mut ResolvedProject) -> Result<DocComment, TicketError> + Send + 'static,
{
    let comment = match run_core(project.clone(), f).await {
        Ok(comment) => comment,
        Err(err) => return error_response(err),
    };
    let row = without_lock(project, move |_, _, places| {
        let located = places?.locate(vec![comment]);
        Ok(located.iter().map(Located::json).next())
    })
    .await;
    match row {
        Ok(row) => output_response(&Output::new("", json!(row))),
        Err(err) => error_response(err),
    }
}

/// Run `f` with the project's root, its task dir and where its comments are
/// on the blocking pool, after its mutex was let go.
async fn without_lock<T, F>(project: SharedProject, f: F) -> Result<T, TicketError>
where
    F: FnOnce(PathBuf, PathBuf, Result<Places, TicketError>) -> Result<T, TicketError>
        + Send
        + 'static,
    T: Send + 'static,
{
    let job = tokio::task::spawn_blocking(move || {
        let (root, task_dir, places) = {
            let resolved = project
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                resolved.root.clone(),
                resolved.task_dir.clone(),
                Places::of(&resolved),
            )
        };
        f(root, task_dir, places)
    });
    job.await.unwrap_or_else(|join| {
        Err(TicketError::new(
            ErrorKind::Io,
            format!("the request worker failed: {join}"),
        ))
    })
}
