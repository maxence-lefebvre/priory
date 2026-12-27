use super::*;

/// Sends a GET without the token and returns the status, the headers in lowercase and the body.
fn fetch(address: &str, path: &str) -> (u16, String, Vec<u8>) {
    fetch_with(address, path, "")
}

/// [`fetch`] with `extra` header lines, each ending in `\r\n`.
fn fetch_with(address: &str, path: &str, extra: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    let head =
        format!("GET {path} HTTP/1.1\r\nHost: {address}\r\n{extra}Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&response[..end]).to_lowercase();
    let status = head[9..12].parse().unwrap();
    (status, head, response[end + 4..].to_vec())
}

#[test]
fn the_web_view_serves_every_file_with_its_type_and_a_strict_policy_without_the_token() {
    let mut setup = Setup::new("web-files", SERVE);
    let address = setup.start(&["serve", &setup.factory()]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dist = root.join("crates/priory-core/web/dist");
    let chart = format!(
        "/chart.{}.js",
        fs::read_to_string(dist.join("chart.hash")).unwrap()
    );
    let mut files: Vec<String> = fs::read_dir(root.join("design/fonts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "woff2"))
        .map(|path| format!("/fonts/{}", path.file_name().unwrap().to_str().unwrap()))
        .collect();
    files.extend(
        [
            "/index.html",
            "/boot.js",
            "/app.js",
            "/md-worker.js",
            "/licenses.txt",
            "/sw.js",
            "/app.css",
            "/manifest.webmanifest",
        ]
        .map(str::to_owned),
    );
    files.push(chart.clone());
    files.extend(
        [
            "/tokens/structure.css",
            "/tokens/themes.css",
            "/favicon.ico",
            "/favicon.svg",
            "/apple-touch-icon.png",
            "/icon-192.png",
            "/icon-512.png",
            "/icon-maskable-192.png",
            "/icon-maskable-512.png",
        ]
        .map(str::to_owned),
    );
    assert!(files.len() > 12, "{files:?}");

    for path in &files {
        let (status, head, body) = fetch(&address, path);
        let expected = match path.rsplit('.').next().unwrap() {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "txt" => "text/plain; charset=utf-8",
            "woff2" => "font/woff2",
            "ico" => "image/x-icon",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "webmanifest" => "application/manifest+json",
            other => panic!("no type expected for .{other}"),
        };
        assert_eq!(status, 200, "{path}: {}", String::from_utf8_lossy(&body));
        assert_eq!(header(&head, "content-type"), Some(expected), "{path}");
        assert_eq!(
            header(&head, "x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
        assert!(!body.is_empty(), "{path}");
    }

    // The worker's install fails whole when one file it caches is missing.
    let worker =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../priory-core/web/sw.js"))
            .unwrap();
    let cached = worker
        .lines()
        .find_map(|line| line.strip_prefix("const FILES = ["))
        .unwrap();
    for path in cached.split('"').filter(|part| part.starts_with('/')) {
        assert_eq!(fetch(&address, path).0, 200, "{path}");
    }

    // The bundles are committed; the view models they hold are not served on their own.
    for (name, path) in [
        ("app.js", "/app.js"),
        ("md-worker.js", "/md-worker.js"),
        ("chart.js", chart.as_str()),
    ] {
        let bundle = fs::read(dist.join(name)).unwrap();
        assert_eq!(fetch(&address, path).2, bundle, "{name}");
    }
    // chart.js is served under this build's hash alone, so a page of another build never draws with it.
    let app = String::from_utf8(fs::read(dist.join("app.js")).unwrap()).unwrap();
    assert!(
        app.contains(&format!("import(\"{chart}\")")),
        "app.js imports {chart}"
    );
    for path in ["/chart.js", "/chart.000000000000.js"] {
        assert_eq!(fetch(&address, path).0, 404, "{path}");
    }
    // The diff's files likewise, under /diff.<hash>/, which only the review page imports.
    let diff = fs::read_to_string(dist.join("diff.hash")).unwrap();
    for entry in fs::read_dir(dist.join("diff")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let path = format!("/diff.{diff}/{name}");
        let (status, head, body) = fetch(&address, &path);
        assert_eq!(status, 200, "{path}");
        assert_eq!(
            header(&head, "content-type"),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(
            body,
            fs::read(dist.join("diff").join(&name)).unwrap(),
            "{path}"
        );
    }
    assert!(
        app.contains(&format!("/diff.{diff}/"))
            && app.contains("\"page.js\"")
            && app.contains("\"view.js\""),
        "app.js imports the page and the diff from this build's folder"
    );
    for path in ["/diff.000000000000/view.js", "/diff.js"] {
        assert_eq!(fetch(&address, path).0, 404, "{path}");
    }
    let licenses = fs::read(root.join("crates/priory-core/web/dist/LICENSES.txt")).unwrap();
    assert_eq!(fetch(&address, "/licenses.txt").2, licenses);
    let licenses = String::from_utf8(licenses).unwrap();
    for font in files.iter().filter_map(|path| path.strip_prefix("/fonts/")) {
        assert!(licenses.contains(font), "/licenses.txt names {font}");
    }
    assert!(
        licenses.contains("lucide (ISC AND MIT)"),
        "the icons' license"
    );
    assert_eq!(fetch(&address, "/asks.js").0, 404);

    let (status, head, index) = fetch(&address, "/asks/42");
    assert_eq!(status, 200);
    assert_eq!(index, fetch(&address, "/").2);
    assert_eq!(
        header(&head, "content-security-policy"),
        Some(
            "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
             img-src 'self' blob:; media-src blob:; connect-src 'self'; manifest-src 'self'; \
             worker-src 'self'; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        )
    );
    assert_eq!(fetch(&address, "/asks/cache.ship").2, index);
    assert_eq!(fetch(&address, "/nothing.js").0, 404);
    assert_eq!(fetch(&address, "/fonts/nothing.woff2").0, 404);
    assert_eq!(fetch(&address, "/api/views").0, 401);
}

/// Each font's URL carries the start of the sha256 of its bytes, so a phone that installed the app
/// fetches a font again when its file changes, and boot.js preloads the URL app.css names.
#[test]
fn every_font_is_named_under_the_hash_of_its_bytes() {
    use sha2::{Digest, Sha256};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let web = root.join("crates/priory-core/web");
    let css = fs::read_to_string(web.join("app.css")).unwrap();
    let boot = fs::read_to_string(web.join("boot.js")).unwrap();
    let named = |text: &str| -> Vec<(String, String)> {
        text.split("/fonts/")
            .skip(1)
            .filter_map(|rest| {
                let (name, rest) = rest.split_once("?v=")?;
                Some((
                    name.to_owned(),
                    rest.chars().take_while(char::is_ascii_hexdigit).collect(),
                ))
            })
            .collect()
    };
    let in_css = named(&css);
    let fonts: Vec<String> = fs::read_dir(root.join("design/fonts"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".woff2"))
        .collect();
    for font in &fonts {
        assert!(
            in_css.iter().any(|(name, _)| name == font),
            "app.css names /fonts/{font}?v=<hash>"
        );
    }
    let preloaded = named(&boot);
    assert_eq!(preloaded.len(), 2, "boot.js preloads Cobalt's two fonts");
    for (name, version) in in_css.iter().chain(&preloaded) {
        let digest = Sha256::digest(fs::read(root.join("design/fonts").join(name)).unwrap());
        let hash: String = digest[..4]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(version, &hash, "/fonts/{name} is named with ?v={hash}");
    }
}

/// The bytes a Brotli `body` decodes to.
fn unbrotli(body: &[u8]) -> Vec<u8> {
    let mut plain = Vec::new();
    brotli::BrotliDecompress(&mut &body[..], &mut plain).unwrap();
    plain
}

#[test]
fn a_web_file_goes_out_in_brotli_only_to_a_browser_that_takes_it_with_a_tag_for_each_form() {
    let mut setup = Setup::new("web-encodings", SERVE);
    let address = setup.start(&["serve", &setup.factory()]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = fs::read(root.join("crates/priory-core/web/dist/app.js")).unwrap();
    let length = |head: &str| header(head, "content-length").map(|n| n.parse::<usize>().unwrap());

    let (status, head, body) = fetch_with(
        &address,
        "/app.js",
        "Accept-Encoding: gzip, deflate, br, zstd\r\n",
    );
    assert_eq!(status, 200);
    assert_eq!(header(&head, "content-encoding"), Some("br"));
    assert_eq!(header(&head, "vary"), Some("accept-encoding"));
    assert_eq!(header(&head, "cache-control"), Some("no-cache"));
    assert_eq!(length(&head), Some(body.len()));
    assert!(body.len() < app.len() / 3, "{} bytes", body.len());
    assert_eq!(unbrotli(&body), app);
    let brotli_tag = header(&head, "etag").unwrap().to_owned();
    assert!(brotli_tag.ends_with("-br\""), "{brotli_tag}");

    // No header, an encoding the server lacks, and Brotli refused all get the plain file.
    let mut plain_tag = String::new();
    for extra in [
        "",
        "Accept-Encoding: zstd\r\n",
        "Accept-Encoding: gzip, br;q=0\r\n",
    ] {
        let (status, head, body) = fetch_with(&address, "/app.js", extra);
        assert_eq!(status, 200, "{extra}");
        assert_eq!(header(&head, "content-encoding"), None, "{extra}");
        assert_eq!(header(&head, "vary"), Some("accept-encoding"), "{extra}");
        assert_eq!(length(&head), Some(app.len()), "{extra}");
        assert_eq!(body, app, "{extra}");
        plain_tag = header(&head, "etag").unwrap().to_owned();
        assert_eq!(
            format!("{}-br\"", &plain_tag[..plain_tag.len() - 1]),
            brotli_tag
        );
    }

    // The server sends no ranges: a range request gets the whole file.
    let (status, head, body) = fetch_with(
        &address,
        "/app.js",
        "Accept-Encoding: br\r\nRange: bytes=0-99\r\n",
    );
    assert_eq!(status, 200);
    assert_eq!(header(&head, "content-range"), None);
    assert_eq!(length(&head), Some(body.len()));
    assert_eq!(unbrotli(&body), app);

    // A browser that holds a form gets 304 for that form alone, with its tag and Vary.
    for (accept, held, status) in [
        ("", &plain_tag, 304),
        ("Accept-Encoding: br\r\n", &brotli_tag, 304),
        ("Accept-Encoding: br\r\n", &plain_tag, 200),
        ("", &brotli_tag, 200),
    ] {
        let extra = format!("{accept}If-None-Match: W/{held}, \"other\"\r\n");
        let (got, head, body) = fetch_with(&address, "/app.js", &extra);
        assert_eq!(got, status, "{extra}");
        assert_eq!(header(&head, "vary"), Some("accept-encoding"), "{extra}");
        if status == 304 {
            assert_eq!(header(&head, "etag"), Some(held.as_str()), "{extra}");
            assert_eq!(length(&head), None, "{extra}");
            assert!(body.is_empty(), "{extra}");
        }
    }

    // A file with no compressed form: plain whatever the browser takes, and no Vary.
    let icon = fs::read(root.join("design/logo/icon-192.png")).unwrap();
    let (status, head, body) = fetch_with(&address, "/icon-192.png", "Accept-Encoding: br\r\n");
    assert_eq!(status, 200);
    assert_eq!(header(&head, "content-encoding"), None);
    assert_eq!(header(&head, "vary"), None);
    assert_eq!(length(&head), Some(icon.len()));
    assert_eq!(body, icon);
    let tag = header(&head, "etag").unwrap().to_owned();
    let (status, _, _) = fetch_with(
        &address,
        "/icon-192.png",
        &format!("If-None-Match: {tag}\r\n"),
    );
    assert_eq!(status, 304);

    // Every page path serves the same index, under one tag.
    let (_, page, _) = fetch(&address, "/asks/42");
    let (_, index, _) = fetch(&address, "/");
    assert_eq!(header(&page, "etag"), header(&index, "etag"));

    // The API is never stored.
    let (status, head, _) = fetch(&address, "/api/views");
    assert_eq!(status, 401);
    assert_eq!(header(&head, "cache-control"), Some("no-store"));
}
