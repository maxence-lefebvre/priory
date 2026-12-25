use super::*;

/// Sends a GET without the token and returns the status, the headers in lowercase and the body.
fn fetch(address: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    let head = format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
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
             img-src 'self' blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        )
    );
    assert_eq!(fetch(&address, "/asks/cache.ship").2, index);
    assert_eq!(fetch(&address, "/nothing.js").0, 404);
    assert_eq!(fetch(&address, "/fonts/nothing.woff2").0, 404);
    assert_eq!(fetch(&address, "/api/views").0, 401);
}
