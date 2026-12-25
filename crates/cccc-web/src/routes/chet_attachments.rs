use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State, multipart::MultipartRejection},
    http::{HeaderValue, header},
    response::Response,
    routing::{get, post},
};
use cccc_core::chet_attachments::{self, ChetAttachmentUpload, MAX_ATTACHMENT_BYTES};
use serde::Deserialize;
use serde_json::json;
use std::io;

use super::chet::require_interactive_web;
use super::file_response::{content_disposition, sanitize_filename};
use crate::{
    AppState,
    api::{ApiError, ApiResult, format_byte_limit, success},
};

const MULTIPART_OVERHEAD_BYTES: usize = 1024 * 1024;

pub(super) fn routes() -> Router<AppState> {
    let upload_route = Router::new()
        .route("/api/v1/chet/attachments", post(upload))
        .layer(DefaultBodyLimit::max(
            MAX_ATTACHMENT_BYTES + MULTIPART_OVERHEAD_BYTES,
        ));
    Router::new()
        .merge(upload_route)
        .route("/api/v1/chet/attachments/{sha256}", get(download))
}

#[derive(Default, Deserialize)]
struct DownloadQuery {
    filename: Option<String>,
    download: Option<bool>,
}

fn attachment_too_large() -> ApiError {
    ApiError::payload_too_large(
        "attachment_too_large",
        format!(
            "Attachment exceeds the {} limit",
            format_byte_limit(MAX_ATTACHMENT_BYTES)
        ),
    )
}

/// Only raster images identified by file signature may render inline; active
/// formats such as SVG, HTML, and PDF are always served as downloads.
pub(crate) fn inline_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis")
    {
        Some("image/avif")
    } else {
        None
    }
}

fn resolve_upload_mime_type(prefix: &[u8], client_mime: Option<&str>, filename: &str) -> String {
    if let Some(detected) = inline_image_content_type(prefix) {
        return detected.to_owned();
    }
    if let Some(mime) = client_mime.map(str::trim).filter(|value| {
        !value.is_empty()
            && value.len() <= chet_attachments::MAX_MIME_TYPE_BYTES
            && !value.chars().any(char::is_control)
            && *value != "application/octet-stream"
    }) {
        return mime.to_owned();
    }
    mime_guess::from_path(filename)
        .first_or_octet_stream()
        .essence_str()
        .to_owned()
}

async fn upload(
    State(state): State<AppState>,
    multipart: Result<Multipart, MultipartRejection>,
) -> ApiResult {
    require_interactive_web(&state)?;
    let mut multipart = multipart.map_err(|rejection| ApiError::bad(rejection.body_text()))?;
    let mut uploaded: Option<(chet_attachments::StoredAttachment, String, String)> = None;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|error| ApiError::from_multipart(error, attachment_too_large))?
    {
        let name = field.name().unwrap_or("");
        if name != "file" {
            return Err(ApiError::bad(
                "Only a single multipart field named 'file' is supported",
            ));
        }
        if uploaded.is_some() {
            return Err(ApiError::bad("Only one file may be uploaded per request"));
        }
        let filename = sanitize_filename(field.file_name().unwrap_or("attachment"));
        let client_mime = field.content_type().map(str::to_owned);
        let mut staging = ChetAttachmentUpload::new(&state.home)
            .map_err(|error| ApiError::bad(error.to_string()))?;
        let mut prefix = Vec::with_capacity(16);
        let mut total = 0_usize;
        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|error| ApiError::from_multipart(error, attachment_too_large))?
        {
            total = total.saturating_add(chunk.len());
            if total > MAX_ATTACHMENT_BYTES {
                return Err(attachment_too_large());
            }
            if prefix.len() < 16 {
                let take = (16 - prefix.len()).min(chunk.len());
                prefix.extend_from_slice(&chunk[..take]);
            }
            staging
                .write_chunk(&chunk)
                .map_err(|error| ApiError::bad(error.to_string()))?;
        }
        let stored = staging
            .finish()
            .map_err(|error| ApiError::bad(error.to_string()))?;
        let mime_type = resolve_upload_mime_type(&prefix, client_mime.as_deref(), &filename);
        uploaded = Some((stored, filename, mime_type));
    }
    let Some((stored, title, mime_type)) = uploaded else {
        return Err(ApiError::bad("A 'file' multipart field is required"));
    };
    Ok(success(json!({
        "path": stored.path,
        "title": title,
        "mime_type": mime_type,
        "bytes": stored.bytes,
        "sha256": stored.sha256,
    })))
}

async fn download(
    State(state): State<AppState>,
    Path(sha256): Path<String>,
    Query(query): Query<DownloadQuery>,
) -> Result<Response, ApiError> {
    require_interactive_web(&state)?;
    let path = chet_attachments::resolve(&state.home, &sha256).map_err(|error| {
        if error.kind() == io::ErrorKind::InvalidInput {
            ApiError::bad("Invalid attachment path")
        } else {
            ApiError::not_found("Attachment not found")
        }
    })?;
    let prefix = super::file_response::prefix(&path, 16)
        .await
        .map_err(|_| ApiError::not_found("Attachment not found"))?;
    let filename = query
        .filename
        .as_deref()
        .map(sanitize_filename)
        .filter(|value| !value.is_empty())
        .unwrap_or(sha256);
    let force_download = query.download.unwrap_or(false);
    let detected_image = inline_image_content_type(&prefix);
    let (content_type, disposition) = match (force_download, detected_image) {
        (false, Some(image_mime)) => (image_mime, content_disposition("inline", &filename)),
        _ => (
            detected_image.unwrap_or("application/octet-stream"),
            content_disposition("attachment", &filename),
        ),
    };
    let mut response = super::file_response::stream(
        &path,
        content_type,
        Some("private, no-cache"),
        Some(&disposition),
    )
    .await
    .map_err(|_| ApiError::not_found("Attachment not found"))?;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

#[cfg(test)]
#[path = "chet_attachments_tests.rs"]
mod tests;
