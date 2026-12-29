//! A signature made in another app, read from the file it was saved in: an HTML signature with
//! the pictures it shows, or a plain-text one.
//!
//! Settings keep only the pictures a signature holds itself (see [`super::sanitize_html`]), so
//! each picture the file shows from beside it, from elsewhere on this device or from the web is
//! read once here and kept in the signature.
use super::{MAX_SIGNATURE_BYTES, is_embedded_picture, picture_addresses, sanitize_html_embedding};
use crate::{
    error::{CoreError, Result},
    net::public_https,
};
use base64::Engine;
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
};
use url::Url;

/// A signature file can be this large, before its pictures are added.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// A picture can be this large, which leaves its signature room for some text, as one picture
/// takes a third more once written into it.
const MAX_PICTURE_BYTES: usize = 160 * 1024;
/// A signature shows at most this many pictures from outside it.
const MAX_PICTURES: usize = 20;
/// What a signature from a file without a name of its own is called.
const UNNAMED: &str = "Imported signature";

/// A signature read from a file, for the person to look over in the composer and save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedSignature {
    /// The file's name without its extension.
    pub name: String,
    /// The signature, cleaned as Settings keep it, with the pictures it could read.
    pub html: String,
    /// How many pictures it shows that couldn't be read, or aren't pictures a signature can
    /// hold, and so are left out.
    pub left_out_pictures: usize,
}

/// Reads the signature in the file at `path`. Pictures it shows from beside it or elsewhere on
/// this device are read from there, and those on the web are downloaded once, from a public
/// https address.
pub async fn import_file(path: &Path) -> Result<ImportedSignature> {
    let bytes = read_at_most(path, MAX_FILE_BYTES).await?.ok_or_else(|| {
        CoreError::Other(format!(
            "A signature file can be at most {} KiB",
            MAX_FILE_BYTES / 1024
        ))
    })?;
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_text = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("txt"));
    imported(&name, &bytes, is_text, path.parent(), download).await
}

/// The signature in `bytes`, from a file called `name` in the folder `folder`. `download` gets a
/// picture from the web.
async fn imported<F, Fut>(
    name: &str,
    bytes: &[u8],
    is_text: bool,
    folder: Option<&Path>,
    download: F,
) -> Result<ImportedSignature>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Option<Vec<u8>>>,
{
    let text = decoded(bytes);
    let name = signature_name(name);
    if is_text || !looks_like_html(&text) {
        let text = text.trim();
        if text.is_empty() {
            return Err(empty());
        }
        return Ok(ImportedSignature {
            name,
            html: super::text_html(text),
            left_out_pictures: 0,
        });
    }
    let body = body_of(&text);
    let addresses = picture_addresses(body);
    let mut embedded = HashMap::new();
    for address in addresses
        .iter()
        .filter(|a| !is_embedded_picture(a))
        .take(MAX_PICTURES)
    {
        let picture = if is_on_the_web(address) {
            download(address.clone()).await
        } else {
            match local_path(address, folder) {
                Some(path) => read_at_most(&path, MAX_PICTURE_BYTES).await.ok().flatten(),
                None => None,
            }
        };
        if let Some(src) = picture.as_deref().and_then(data_address) {
            embedded.insert(address.clone(), src);
        }
    }
    let left_out_pictures = addresses
        .iter()
        .filter(|address| !is_embedded_picture(address) && !embedded.contains_key(*address))
        .count();
    let html = sanitize_html_embedding(body, embedded);
    if html.len() > MAX_SIGNATURE_BYTES {
        return Err(CoreError::Other(format!(
            "This signature and its pictures take more than the {} KiB a signature can have",
            MAX_SIGNATURE_BYTES / 1024
        )));
    }
    if crate::mime::html_to_text(&html).trim().is_empty() && !html.contains("<img") {
        return Err(empty());
    }
    Ok(ImportedSignature {
        name,
        html,
        left_out_pictures,
    })
}

fn empty() -> CoreError {
    CoreError::Other("This file has no signature in it".into())
}

/// The file's name as the signature's, within the 100 bytes a signature's name can have.
fn signature_name(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return UNNAMED.into();
    }
    let mut end = name.len().min(100);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].trim_end().to_owned()
}

/// The text of a file other apps saved: UTF-8, UTF-16 with its byte order mark, the character
/// set an HTML file names, or else Windows-1252, as older mail apps on Windows write.
fn decoded(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode_with_bom_removal(bytes).0.into_owned();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let encoding = named_charset(bytes).unwrap_or(encoding_rs::WINDOWS_1252);
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

/// The character set an HTML file's `<meta>` names in its first kilobyte.
fn named_charset(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let at = head.find("charset=")? + "charset=".len();
    let label: String = head[at..]
        .trim_start_matches(['"', '\''])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
        .collect();
    encoding_rs::Encoding::for_label(label.as_bytes())
}

/// Whether `text` has an HTML tag in it, rather than being plain text.
fn looks_like_html(text: &str) -> bool {
    text.match_indices('<').any(|(at, _)| {
        text[at + 1..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_alphabetic() || next == '!' || next == '/')
    })
}

/// What a whole HTML document shows: its `<body>`, without its `<head>`, whose title would
/// otherwise end up in the signature as text.
fn body_of(html: &str) -> &str {
    let lower = html.to_ascii_lowercase();
    let tag_end = |from: usize| lower[from..].find('>').map(|end| from + end + 1);
    if let Some(start) = find_tag(&lower, "<body").and_then(tag_end) {
        let end = lower[start..]
            .find("</body")
            .map_or(html.len(), |end| start + end);
        return &html[start..end];
    }
    if let Some(start) = lower.find("</head").and_then(tag_end) {
        return &html[start..];
    }
    html
}

/// Where the tag `name` (as `<name`, in lowercase) starts in `lower`, and not a longer tag.
fn find_tag(lower: &str, name: &str) -> Option<usize> {
    lower.match_indices(name).map(|(at, _)| at).find(|&at| {
        lower[at + name.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_whitespace() || next == '>' || next == '/')
    })
}

fn is_on_the_web(address: &str) -> bool {
    Url::parse(address.trim()).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Where on this device the picture at `address` is: a `file:` address, or one relative to the
/// signature's `folder`. A file moved here from another device names a folder that may not be
/// here, so a picture that isn't there is looked for beside the signature.
fn local_path(address: &str, folder: Option<&Path>) -> Option<PathBuf> {
    let address = address.trim();
    let named = match Url::parse(address) {
        Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
        Ok(_) => return None,
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            let base = Url::from_directory_path(folder?).ok()?;
            base.join(address).ok()?.to_file_path().ok()?
        }
        Err(_) => return None,
    };
    if named.is_file() {
        return Some(named);
    }
    let beside = folder?.join(named.file_name()?);
    beside.is_file().then_some(beside)
}

/// At most `limit` bytes of the file at `path`, or `None` when it has more.
async fn read_at_most(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path).await?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes).await?;
    Ok((bytes.len() <= limit).then_some(bytes))
}

/// `picture` as an address that holds it, when it's a PNG, JPEG, GIF or WebP picture, the kinds
/// a signature can hold, whatever the file or server called it.
fn data_address(picture: &[u8]) -> Option<String> {
    let kind = if picture.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if picture.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpeg"
    } else if picture.starts_with(b"GIF87a") || picture.starts_with(b"GIF89a") {
        "gif"
    } else if picture.len() > 12 && &picture[..4] == b"RIFF" && &picture[8..12] == b"WEBP" {
        "webp"
    } else {
        return None;
    };
    let data = base64::engine::general_purpose::STANDARD.encode(picture);
    Some(format!("data:image/{kind};base64,{data}"))
}

/// A picture from the web, when its address is a public https one and it's no larger than a
/// signature's picture can be.
async fn download(address: String) -> Option<Vec<u8>> {
    let url = public_https::url(address.trim()).ok()?;
    let client = public_https::client(&url).await.ok()?;
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut picture = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        picture.extend_from_slice(&chunk);
        if picture.len() > MAX_PICTURE_BYTES {
            return None;
        }
    }
    Some(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    fn png_address() -> String {
        data_address(PNG).unwrap()
    }

    async fn no_web(_: String) -> Option<Vec<u8>> {
        None
    }

    async fn import(name: &str, html: &str, folder: Option<&Path>) -> ImportedSignature {
        imported(name, html.as_bytes(), false, folder, no_web)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_signature_keeps_the_picture_beside_its_file() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("logo.png"), PNG).unwrap();
        let html = "<table role=\"presentation\"><tr><td><img src=\"logo.png\" alt=\"Logo\" \
                    width=\"180\"></td><td><b>Alex Doe</b></td></tr></table>";
        let signature = import("work", html, Some(folder.path())).await;
        assert!(
            signature
                .html
                .contains(&format!("src=\"{}\"", png_address())),
            "{}",
            signature.html
        );
        assert!(signature.html.contains("<b>Alex Doe</b>"));
        assert_eq!(signature.name, "work");
        assert_eq!(signature.left_out_pictures, 0);
    }

    /// A signature saved on another device names its picture in a folder of that device.
    #[tokio::test]
    async fn a_picture_from_a_folder_not_here_is_found_beside_the_signature() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("logo.png"), PNG).unwrap();
        let html = "<p>Alex</p><img src=\"file:///home/someone-else/Signature/logo.png\">";
        let signature = import("sig", html, Some(folder.path())).await;
        assert!(
            signature.html.contains(&png_address()),
            "{}",
            signature.html
        );
        assert_eq!(signature.left_out_pictures, 0);
    }

    #[tokio::test]
    async fn a_picture_named_by_its_full_path_is_read_from_there() {
        let pictures = tempfile::tempdir().unwrap();
        let logo = pictures.path().join("my logo.png");
        std::fs::write(&logo, PNG).unwrap();
        let address = Url::from_file_path(&logo).unwrap();
        let html = format!("<p>Alex</p><img src=\"{address}\">");
        let signature = import("sig", &html, None).await;
        assert!(
            signature.html.contains(&png_address()),
            "{}",
            signature.html
        );
    }

    #[tokio::test]
    async fn a_picture_on_the_web_is_downloaded_once_into_the_signature() {
        let asked = std::sync::Mutex::new(Vec::new());
        let html = "<p>Alex</p><img src=\"https://example.org/logo.png\">\
                    <img src=\"https://example.org/logo.png\">";
        let signature = imported("sig", html.as_bytes(), false, None, |address| {
            asked.lock().unwrap().push(address);
            async { Some(PNG.to_vec()) }
        })
        .await
        .unwrap();
        assert_eq!(*asked.lock().unwrap(), ["https://example.org/logo.png"]);
        assert_eq!(signature.html.matches(&png_address()).count(), 2);
        assert!(!signature.html.contains("example.org/logo.png"));
    }

    #[tokio::test]
    async fn pictures_that_cant_be_read_are_left_out_and_counted() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("drawing.svg"), "<svg/>").unwrap();
        let html = "<p>Alex</p><img src=\"https://example.org/gone.png\">\
                    <img src=\"missing.png\"><img src=\"drawing.svg\"><img src=\"cid:logo\">\
                    <img src=\"{own}\">"
            .replace("{own}", &png_address());
        let signature = import("sig", &html, Some(folder.path())).await;
        assert_eq!(signature.left_out_pictures, 4);
        assert_eq!(
            signature.html.matches("<img").count(),
            1,
            "{}",
            signature.html
        );
        assert!(signature.html.contains("<p>Alex</p>"));
    }

    #[tokio::test]
    async fn links_to_files_on_this_device_stay_out() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("logo.png"), PNG).unwrap();
        let html = "<a href=\"file:///etc/passwd\">Alex</a><a href=\"cid:x\">y</a>\
                    <img src=\"logo.png\">";
        let signature = import("sig", html, Some(folder.path())).await;
        assert!(!signature.html.contains("file:"), "{}", signature.html);
        assert!(!signature.html.contains("cid:"), "{}", signature.html);
        assert!(signature.html.contains(&png_address()));
    }

    #[tokio::test]
    async fn a_whole_html_document_gives_only_what_its_body_shows() {
        let html = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Signature \
                    draft</title><style>p{color:red}</style></head><body style=\"margin:0\">\
                    <p>Alex Doe</p><script>alert(1)</script></body></html>";
        let signature = import("sig", html, None).await;
        assert_eq!(signature.html, "<p>Alex Doe</p>");
    }

    #[tokio::test]
    async fn a_text_file_is_a_plain_signature() {
        let text = "Alex Doe\nExample Ltd <hello@example.org>\n";
        let signature = imported("k9", text.as_bytes(), true, None, no_web)
            .await
            .unwrap();
        assert_eq!(
            signature.html,
            "<div>Alex Doe<br>Example Ltd &lt;hello@example.org&gt;</div>"
        );
        // A file without a known extension is read as text when it holds no tags.
        let plain = imported("sig", b"Alex Doe", false, None, no_web)
            .await
            .unwrap();
        assert_eq!(plain.html, "<div>Alex Doe</div>");
    }

    #[tokio::test]
    async fn older_apps_text_keeps_its_letters() {
        let html = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; \
                     charset=iso-8859-1\"></head><body><p>Gr\xfc\xdfe, J\xf6rg</p></body></html>";
        let signature = imported("sig", html, false, None, no_web).await.unwrap();
        assert_eq!(signature.html, "<p>Grüße, Jörg</p>");
        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("<p>Zoë</p>".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let signature = imported("sig", &utf16, false, None, no_web).await.unwrap();
        assert_eq!(signature.html, "<p>Zoë</p>");
    }

    #[tokio::test]
    async fn a_signature_too_large_with_its_pictures_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let mut picture = PNG.to_vec();
        picture.resize(MAX_PICTURE_BYTES, 0);
        for name in ["a.png", "b.png"] {
            std::fs::write(folder.path().join(name), &picture).unwrap();
        }
        let html = "<p>Alex</p><img src=\"a.png\"><img src=\"b.png\">";
        let refused = imported("sig", html.as_bytes(), false, Some(folder.path()), no_web).await;
        assert!(refused.is_err());
        // One picture larger than a signature's picture can be is left out.
        picture.push(0);
        std::fs::write(folder.path().join("a.png"), &picture).unwrap();
        let signature = import("sig", "<p>Alex</p><img src=\"a.png\">", Some(folder.path())).await;
        assert_eq!(signature.left_out_pictures, 1);
    }

    #[tokio::test]
    async fn a_file_without_a_signature_is_refused() {
        for html in [
            "",
            "  \n",
            "<html><head><title>x</title></head><body> </body></html>",
        ] {
            let refused = imported("sig", html.as_bytes(), false, None, no_web).await;
            assert!(refused.is_err(), "{html:?}");
        }
    }

    #[test]
    fn a_long_or_empty_file_name_still_names_the_signature() {
        assert_eq!(signature_name("  "), UNNAMED);
        let long = "ü".repeat(80);
        let name = signature_name(&long);
        assert!(name.len() <= 100 && long.starts_with(&name), "{name}");
    }

    #[tokio::test]
    async fn the_imported_signature_saves_as_it_was_shown() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("logo.png"), PNG).unwrap();
        let html = "<table cellpadding=\"0\" style=\"border-collapse:collapse;color:#0a1e14\">\
                    <tr><td style=\"border-right:1px solid #e0e0e0\"><a href=\"https://example.org\">\
                    <img src=\"logo.png\" width=\"180\" height=\"50\" alt=\"Example\"></a></td>\
                    <td><a href=\"tel:+15550100\">+1 555 0100</a></td></tr></table>";
        let signature = import("sig", html, Some(folder.path())).await;
        // Saving cleans a signature again, and keeps it under the size limit.
        assert!(signature.html.len() <= MAX_SIGNATURE_BYTES);
        let saved = super::super::sanitize_html(&signature.html);
        assert_eq!(saved, signature.html);
        assert!(saved.contains(&png_address()));
        assert!(saved.contains("href=\"tel:+15550100\""));
    }
}
