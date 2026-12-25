//! Looks up the releases of an app and downloads verified files.
//!
//! Nothing is installed unless it came through here.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Error, Update, UpdaterBuilder, UpdaterExt};
use url::Url;

use crate::catalog::ManagedApp;
use crate::status::Latest;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const USER_AGENT: &str = "app-launcher";

#[cfg(test)]
thread_local! {
    /// Lets a test say what `https_only` answers, one answer for each client that is built.
    static HTTPS_ONLY_ANSWERS: std::cell::RefCell<std::collections::VecDeque<bool>> =
        Default::default();
}

/// Whether a client may use only `https`, for the first URL and for every redirect. Only
/// debug builds allow `http`, for the local server of the tests.
fn https_only() -> bool {
    #[cfg(test)]
    if let Some(answer) = HTTPS_ONLY_ANSWERS.with_borrow_mut(|answers| answers.pop_front()) {
        return answer;
    }
    !cfg!(debug_assertions)
}

/// Why something could not be fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchProblem {
    Unreachable,
    /// The release has no file for this PC.
    Unsupported,
    /// The signature or the version does not match.
    BadSignature,
}

/// The versions that can be picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// Newest first.
    pub found: Vec<Version>,
    /// The versions whose information did not arrive, newest first.
    pub missing: Vec<Version>,
}

/// The part of a release in the GitHub API that is read here.
#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
}

/// The version of the latest release. A release without a file for this PC is
/// `Ok(Latest::Unsupported)`.
pub async fn latest<R: Runtime>(
    app: &AppHandle<R>,
    managed: &ManagedApp,
) -> Result<Latest, FetchProblem> {
    latest_from(app, managed.pubkey, managed.latest_url()).await
}

/// Newest first, only versions with a file for this PC. `known` keeps the answer for each
/// version found out while the launcher runs.
pub async fn versions<R: Runtime>(
    app: &AppHandle<R>,
    managed: &ManagedApp,
    known: &Mutex<BTreeMap<Version, bool>>,
) -> Result<Versions, FetchProblem> {
    versions_from(
        app,
        managed.pubkey,
        managed.releases_url(),
        |version| managed.version_url(version),
        known,
    )
    .await
}

/// The file of one version, returned only when its signature and its version are right.
/// `progress` gets the bytes received so far and the size of the file, if the server says it.
pub async fn download<R: Runtime>(
    app: &AppHandle<R>,
    managed: &ManagedApp,
    version: &Version,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, FetchProblem> {
    let url = managed.version_url(version);
    download_from(app, managed.pubkey, url, version, progress).await
}

/// The latest release of the launcher itself, when it is newer than the running one and has a
/// file for this PC. Where it is and its key are in `tauri.conf.json`.
pub async fn find_own<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<Option<(Version, Update)>, FetchProblem> {
    newer(updater(app).map_err(|error| fetch_problem(&error))?).await
}

/// The file of an update from `find_own`, returned only when its signature and its version
/// are right.
pub async fn download_own(
    update: &Update,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, FetchProblem> {
    fetch_file(update.clone(), progress).await
}

// The functions below take the URLs so that the tests can use a local server. They are
// private: the rest of the launcher can fetch the information only from the URLs that
// `ManagedApp` builds. The URL of the file comes from that information (`latest.json`), so
// the file is trusted only by its signature, and its URL too must pass `https_only`.

async fn latest_from<R: Runtime>(
    app: &AppHandle<R>,
    pubkey: &str,
    url: Url,
) -> Result<Latest, FetchProblem> {
    match check(app, pubkey, url).await {
        Ok((_, version)) => Ok(Latest::Known(version)),
        Err(error) => match fetch_problem(&error) {
            FetchProblem::Unsupported => Ok(Latest::Unsupported),
            problem => Err(problem),
        },
    }
}

async fn versions_from<R: Runtime>(
    app: &AppHandle<R>,
    pubkey: &str,
    list_url: Url,
    version_url: impl Fn(&Version) -> Url,
    known: &Mutex<BTreeMap<Version, bool>>,
) -> Result<Versions, FetchProblem> {
    let releases = release_list(list_url)
        .await
        .map_err(|_| FetchProblem::Unreachable)?;
    // The lock is never held across an `await`, and the map is whole even after a panic.
    let answers = || known.lock().unwrap_or_else(PoisonError::into_inner);
    let mut offered = Vec::new();
    let mut missing = Vec::new();
    let mut network_failures = 0;
    // One after another, so that a broken network stops the requests.
    for version in release_versions(&releases) {
        let remembered = answers().get(&version).copied();
        let has_file = match remembered {
            Some(has_file) => has_file,
            None if network_failures == 2 => {
                missing.push(version);
                continue;
            }
            None => match check(app, pubkey, version_url(&version)).await {
                Ok((_, announced)) if announced == version => true,
                // `download` would refuse it. It may be put right later.
                Ok(_) => continue,
                // It cannot be read. That may be put right later too.
                Err(Error::Serialization(_) | Error::Semver(_)) => continue,
                Err(error) if fetch_problem(&error) == FetchProblem::Unsupported => false,
                Err(error) => {
                    // Without the error itself: it may hold a URL that lets anyone download.
                    eprintln!("the information of {version} does not arrive");
                    missing.push(version);
                    // The release has the information, so `ReleaseNotFound`, which the plugin
                    // gives for every status that is not a success (429 and 5xx too), says
                    // only that this one does not arrive now. Anything else may be the
                    // network. Each such failure can take as long as `CHECK_TIMEOUT`.
                    if !matches!(error, Error::ReleaseNotFound) {
                        network_failures += 1;
                    }
                    continue;
                }
            },
        };
        answers().insert(version.clone(), has_file);
        if has_file {
            offered.push(version);
        }
    }
    Ok(Versions {
        found: offered,
        missing,
    })
}

async fn download_from<R: Runtime>(
    app: &AppHandle<R>,
    pubkey: &str,
    url: Url,
    version: &Version,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, FetchProblem> {
    let (update, announced) = check(app, pubkey, url)
        .await
        .map_err(|error| fetch_problem(&error))?;
    // `requireSignedVersion` ties the file to the announced number. This ties that number
    // to the version that was asked for.
    if announced != *version {
        return Err(FetchProblem::BadSignature);
    }
    fetch_file(update, progress).await
}

async fn fetch_file(
    mut update: Update,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, FetchProblem> {
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut received = 0;
    // The plugin returns the bytes only after it has verified them.
    update
        .download(
            |chunk, total| {
                received += chunk as u64;
                progress(received, total);
            },
            || {},
        )
        .await
        .map_err(|error| fetch_problem(&error))
}

/// What every request of the updater has in common.
fn updater<R: Runtime>(app: &AppHandle<R>) -> Result<UpdaterBuilder, Error> {
    Ok(app
        .updater_builder()
        // The plugin uses the headers and the client settings for the file too.
        .header(reqwest::header::USER_AGENT, USER_AGENT)?
        .configure_client(|client| client.https_only(https_only()))
        .timeout(CHECK_TIMEOUT))
}

/// What the updater offers to the running launcher.
async fn newer(builder: UpdaterBuilder) -> Result<Option<(Version, Update)>, FetchProblem> {
    let found = async {
        let Some(update) = builder.build()?.check().await? else {
            return Ok(None);
        };
        Ok(Some((Version::parse(&update.version)?, update)))
    };
    match found.await {
        Ok(found) => Ok(found),
        Err(error) => match fetch_problem(&error) {
            FetchProblem::Unsupported => Ok(None),
            problem => Err(problem),
        },
    }
}

/// Reads the update information at `url`, whatever version it announces.
async fn check<R: Runtime>(
    app: &AppHandle<R>,
    pubkey: &str,
    url: Url,
) -> Result<(Update, Version), Error> {
    let update = updater(app)?
        .endpoints(vec![url])?
        .pubkey(pubkey)
        .version_comparator(|_, _| true)
        .build()?
        .check()
        .await?
        // The server answered that it has no release.
        .ok_or(Error::ReleaseNotFound)?;
    let version = Version::parse(&update.version)?;
    Ok((update, version))
}

async fn release_list(url: Url) -> Result<Vec<GithubRelease>, reqwest::Error> {
    // reqwest is built without a crypto provider. The plugin installs the same one.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        // `ring` is deprecated for lacking post-quantum key exchange, but it is the only
        // provider built in. It fails only if another thread installed one in between.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .https_only(https_only())
        .timeout(CHECK_TIMEOUT)
        .build()?
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}

/// The versions of the published releases with update information, newest first. A tag is `v`
/// and the version.
fn release_versions(body: &[GithubRelease]) -> Vec<Version> {
    let mut versions: Vec<Version> = body
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter(|release| {
            release
                .assets
                .iter()
                .any(|asset| asset.name == "latest.json")
        })
        .filter_map(|release| release.tag_name.strip_prefix('v'))
        .filter_map(|number| Version::parse(number).ok())
        .filter(|version| version.pre.is_empty())
        .collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions
}

fn fetch_problem(error: &Error) -> FetchProblem {
    match error {
        // `Base64` and `SignatureUtf8` come from decoding the signature or the key.
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::MissingSignedVersion
        | Error::SignedVersionMismatch { .. } => FetchProblem::BadSignature,
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => FetchProblem::Unsupported,
        _ => FetchProblem::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use tauri::async_runtime::block_on;
    use tauri::test::{MockRuntime, mock_builder};

    use super::*;
    use crate::catalog::CATALOG;

    // Signed with a throwaway key by `tauri signer sign --app-version <version>`,
    // the unversioned one without `--app-version`.
    const PUBKEY: &str = include_str!("../tests/fixtures/test.key.pub");
    const OLD_FILE: &[u8] = include_bytes!("../tests/fixtures/app-0.1.0.bin");
    const OLD_SIGNATURE: &str = include_str!("../tests/fixtures/app-0.1.0.bin.sig");
    const NEW_FILE: &[u8] = include_bytes!("../tests/fixtures/app-0.2.0.bin");
    const NEW_SIGNATURE: &str = include_str!("../tests/fixtures/app-0.2.0.bin.sig");
    const UNVERSIONED_FILE: &[u8] = include_bytes!("../tests/fixtures/app-unversioned.bin");
    const UNVERSIONED_SIGNATURE: &str = include_str!("../tests/fixtures/app-unversioned.bin.sig");
    const INFORMATION: &str = include_str!("../tests/fixtures/latest.json");

    /// An app with the real `tauri.conf.json`, so that its updater settings are tested too.
    fn app() -> tauri::App<MockRuntime> {
        app_with(crate::context())
    }

    fn app_with(context: tauri::Context<MockRuntime>) -> tauri::App<MockRuntime> {
        mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .expect("a mock app")
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    /// The status and the body.
    type Route = (u16, Vec<u8>);

    /// A local HTTP server. A path with status 0 is hung up on, an unknown one is not found.
    #[derive(Clone)]
    struct Server {
        base: String,
        routes: Arc<Mutex<HashMap<String, Route>>>,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let server = Self {
                base: format!("http://{}", listener.local_addr().unwrap()),
                routes: Arc::default(),
                requests: Arc::default(),
            };
            let serving = server.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut head = String::new();
                    let mut reader = BufReader::new(&stream);
                    while reader.read_line(&mut head).unwrap_or(0) > 0 {
                        if head.ends_with("\r\n\r\n") {
                            break;
                        }
                    }
                    let path = head.split(' ').nth(1).unwrap_or_default().to_string();
                    serving.requests.lock().unwrap().push(head);
                    let route = serving.routes.lock().unwrap().get(&path).cloned();
                    let (status, body) = route.unwrap_or((404, Vec::new()));
                    if status == 0 {
                        continue;
                    }
                    // A refused download is closed early by the client, which is fine.
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n",
                        body.len()
                    )
                    .and_then(|()| stream.write_all(&body));
                }
            });
            server
        }

        fn url(&self, path: &str) -> Url {
            Url::parse(&format!("{}{path}", self.base)).unwrap()
        }

        fn serve(&self, path: &str, status: u16, body: impl Into<Vec<u8>>) {
            let route = (status, body.into());
            self.routes.lock().unwrap().insert(path.to_string(), route);
        }

        /// Serves a file and, at `/<announced>.json`, the information that offers it.
        fn publish(&self, announced: &str, file: &[u8], signature: &str) -> Url {
            let file_path = format!("/{announced}.bin");
            let information = INFORMATION
                .replace("{{version}}", announced)
                .replace("{{url}}", self.url(&file_path).as_str())
                .replace("{{signature}}", signature.trim());
            self.serve(&file_path, 200, file);
            let path = format!("/{announced}.json");
            self.serve(&path, 200, information);
            self.url(&path)
        }

        /// Information whose only file is for a computer that does not exist.
        fn publish_for_another_computer(&self, announced: &str) -> Url {
            let information = format!(
                r#"{{"version": "{announced}", "platforms": {{
                    "plan9-mips": {{"url": "{}/x.bin", "signature": ""}}}}}}"#,
                self.base
            );
            let path = format!("/{announced}.json");
            self.serve(&path, 200, information);
            self.url(&path)
        }

        fn paths(&self) -> Vec<String> {
            let requests = self.requests.lock().unwrap();
            let paths = requests.iter().map(|head| head.split(' ').nth(1).unwrap());
            paths.map(str::to_string).collect()
        }
    }

    /// A URL on which nothing listens.
    fn closed_url() -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        Url::parse(&format!("http://{address}/latest.json")).unwrap()
    }

    fn fetch(pubkey: &str, url: Url, wanted: &str) -> Result<Vec<u8>, FetchProblem> {
        let app = app();
        block_on(download_from(
            app.handle(),
            pubkey.trim(),
            url,
            &version(wanted),
            |_, _| {},
        ))
    }

    fn look_up(url: Url) -> Result<Latest, FetchProblem> {
        let app = app();
        block_on(latest_from(app.handle(), PUBKEY.trim(), url))
    }

    fn list(
        server: &Server,
        known: &Mutex<BTreeMap<Version, bool>>,
    ) -> Result<Versions, FetchProblem> {
        let app = app();
        block_on(versions_from(
            app.handle(),
            PUBKEY.trim(),
            server.url("/releases"),
            |version| server.url(&format!("/{version}.json")),
            known,
        ))
    }

    fn answer(found: &[&str], missing: &[&str]) -> Result<Versions, FetchProblem> {
        let versions = |numbers: &[&str]| numbers.iter().copied().map(version).collect();
        Ok(Versions {
            found: versions(found),
            missing: versions(missing),
        })
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> GithubRelease {
        GithubRelease {
            tag_name: tag.to_string(),
            draft,
            prerelease,
            assets: vec![GithubAsset {
                name: "latest.json".into(),
            }],
        }
    }

    /// Releases as the API lists them, each with update information.
    fn release_list(tags: &[&str]) -> String {
        let releases = tags.iter().map(|tag| (*tag, "latest.json"));
        release_list_with(&releases.collect::<Vec<_>>())
    }

    /// Releases with the name of the asset that each has besides the file of the app.
    fn release_list_with(releases: &[(&str, &str)]) -> String {
        let asset = |name: &str| {
            serde_json::json!({
                "name": name, "label": "", "state": "uploaded", "size": 456,
                "content_type": "application/octet-stream"
            })
        };
        let releases: Vec<_> = releases
            .iter()
            .map(|(tag, name)| {
                serde_json::json!({
                    "tag_name": tag, "draft": false, "prerelease": false, "name": "ignored",
                    "assets": [asset("app_universal.app.tar.gz"), asset(name)]
                })
            })
            .collect();
        serde_json::Value::from(releases).to_string()
    }

    /// Commands need futures that can move between threads. Only has to compile.
    #[allow(dead_code)]
    fn the_futures_can_be_used_in_commands(
        app: &AppHandle<MockRuntime>,
        known: &Mutex<BTreeMap<Version, bool>>,
    ) {
        fn assert_send<T: Send>(_: T) {}
        let managed = &CATALOG[0];
        assert_send(latest(app, managed));
        assert_send(versions(app, managed, known));
        assert_send(download(app, managed, &Version::new(0, 1, 0), |_, _| {}));
        assert_send(find_own(app));
    }

    /// Verifies a fixture without the updater, which refuses it for having no version.
    fn verifies(file: &[u8], signature: &str) -> Result<String, minisign_verify::Error> {
        let text = |encoded: &str| {
            String::from_utf8(STANDARD.decode(encoded.trim()).expect("base64")).expect("UTF-8")
        };
        let key = minisign_verify::PublicKey::decode(&text(PUBKEY))?;
        let signature = minisign_verify::Signature::decode(&text(signature))?;
        key.verify(file, &signature, true)?;
        Ok(signature.trusted_comment().to_string())
    }

    #[test]
    fn every_request_is_named_app_launcher() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);

        assert!(fetch(PUBKEY, url, "0.2.0").is_ok());

        assert_eq!(server.paths(), ["/0.2.0.json", "/0.2.0.bin"]);
        for head in server.requests.lock().unwrap().iter() {
            let head = head.to_lowercase();
            assert!(head.contains("user-agent: app-launcher\r\n"), "{head}");
        }
    }

    #[test]
    fn http_is_refused_where_only_https_is_allowed() {
        let answer = |answers: &[bool]| HTTPS_ONLY_ANSWERS.set(answers.iter().copied().collect());
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
        server.serve("/releases", 200, release_list(&[]));

        answer(&[true]);
        assert_eq!(look_up(url.clone()), Err(FetchProblem::Unreachable));
        answer(&[true]);
        assert_eq!(
            list(&server, &Mutex::default()),
            Err(FetchProblem::Unreachable)
        );
        assert!(server.paths().is_empty(), "{:?}", server.paths());

        // The information is read, then the file it points to is refused.
        answer(&[false, true]);
        assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::Unreachable));
        assert_eq!(server.paths(), ["/0.2.0.json"]);
    }

    #[test]
    fn drafts_and_prereleases_are_left_out() {
        let releases = [
            release("v0.3.0", true, false),
            release("v0.2.1", false, true),
            release("v0.2.0", false, false),
            release("v0.10.0", false, false),
            release("nightly", false, false),
            // Not marked as a pre-release on GitHub, but its number says it is one.
            release("v0.11.0-rc.1", false, false),
            release("0.12.0", false, false),
        ];

        assert_eq!(
            release_versions(&releases),
            [version("0.10.0"), version("0.2.0")]
        );
    }

    #[test]
    fn a_file_for_another_computer_is_not_offered() {
        let targets = Error::TargetsNotFound(vec!["plan9-mips".into()]);
        assert_eq!(fetch_problem(&targets), FetchProblem::Unsupported);
        let target = Error::TargetNotFound("plan9-mips".into());
        assert_eq!(fetch_problem(&target), FetchProblem::Unsupported);

        let server = Server::start();
        let url = server.publish_for_another_computer("0.2.0");
        assert_eq!(look_up(url.clone()), Ok(Latest::Unsupported));
        assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::Unsupported));
    }

    #[test]
    fn only_signature_failures_are_bad_signature() {
        let unreadable_key = minisign_verify::PublicKey::decode("").err().unwrap();
        let bad = [
            Error::Minisign(unreadable_key),
            Error::SignatureUtf8("x".into()),
            Error::MissingSignedVersion,
            Error::SignedVersionMismatch {
                signed: "0.1.0".into(),
                announced: "0.2.0".into(),
            },
        ];
        for error in bad {
            assert_eq!(fetch_problem(&error), FetchProblem::BadSignature, "{error}");
        }
        for error in [Error::ReleaseNotFound, Error::Network("status 500".into())] {
            assert_eq!(fetch_problem(&error), FetchProblem::Unreachable, "{error}");
        }
    }

    #[test]
    fn the_latest_version_is_read() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);

        assert_eq!(look_up(url), Ok(Latest::Known(version("0.2.0"))));
        assert_eq!(
            look_up(server.url("/missing.json")),
            Err(FetchProblem::Unreachable)
        );
    }

    #[test]
    fn the_real_file_is_returned() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
        let app = app();
        let mut last = None;

        let file = block_on(download_from(
            app.handle(),
            PUBKEY.trim(),
            url,
            &version("0.2.0"),
            |received, total| last = Some((received, total)),
        ));

        assert_eq!(file.as_deref(), Ok(NEW_FILE));
        let length = NEW_FILE.len() as u64;
        assert_eq!(last, Some((length, Some(length))));
    }

    #[test]
    fn a_changed_file_is_refused() {
        let server = Server::start();
        let mut changed = NEW_FILE.to_vec();
        changed[0] ^= 1;
        let url = server.publish("0.2.0", &changed, NEW_SIGNATURE);

        assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::BadSignature));
    }

    #[test]
    fn another_apps_key_is_refused() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);

        assert_eq!(
            fetch(CATALOG[0].pubkey, url, "0.2.0"),
            Err(FetchProblem::BadSignature)
        );
    }

    #[test]
    fn an_unreadable_signature_is_refused() {
        // Empty, not base64, and base64 of something that is not a signature.
        for signature in ["", "!!", "bm90IGEgc2lnbmF0dXJl"] {
            let server = Server::start();
            let url = server.publish("0.2.0", NEW_FILE, signature);

            assert_eq!(
                fetch(PUBKEY, url, "0.2.0"),
                Err(FetchProblem::BadSignature),
                "{signature:?}"
            );
        }
    }

    #[test]
    fn an_old_file_with_a_new_number_is_refused() {
        // Both fixtures are sound, so they are refused only for their version.
        let server = Server::start();
        let url = server.publish("0.1.0", OLD_FILE, OLD_SIGNATURE);
        assert_eq!(fetch(PUBKEY, url, "0.1.0").as_deref(), Ok(OLD_FILE));
        let comment = verifies(UNVERSIONED_FILE, UNVERSIONED_SIGNATURE).expect("a good signature");
        assert!(!comment.contains("version:"), "{comment}");

        // Signed as 0.1.0, and signed before signatures carried a version. Only
        // `requireSignedVersion` in `tauri.conf.json` refuses the second one.
        for (file, signature) in [
            (OLD_FILE, OLD_SIGNATURE),
            (UNVERSIONED_FILE, UNVERSIONED_SIGNATURE),
        ] {
            let server = Server::start();
            let url = server.publish("0.2.0", file, signature);

            assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::BadSignature));
        }
    }

    #[test]
    fn a_file_for_another_version_is_refused() {
        // The information at the URL of 0.2.0 offers 0.1.0, correctly signed.
        let server = Server::start();
        let url = server.publish("0.1.0", OLD_FILE, OLD_SIGNATURE);

        assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::BadSignature));
        assert_eq!(server.paths(), ["/0.1.0.json"], "nothing is downloaded");
    }

    #[test]
    fn an_unreachable_server_is_told_apart() {
        assert_eq!(look_up(closed_url()), Err(FetchProblem::Unreachable));
        assert_eq!(
            fetch(PUBKEY, closed_url(), "0.2.0"),
            Err(FetchProblem::Unreachable)
        );

        // The information arrives but the file does not.
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
        server.serve("/0.2.0.bin", 500, "");
        assert_eq!(fetch(PUBKEY, url, "0.2.0"), Err(FetchProblem::Unreachable));
    }

    #[test]
    fn only_versions_with_a_file_for_this_computer_are_offered() {
        let server = Server::start();
        // The information of 0.1.0 cannot be read, and 0.0.2 announces a different version.
        let tags = ["v0.0.2", "v0.1.0", "v0.2.0", "v0.3.0"];
        server.serve("/releases", 200, release_list(&tags));
        server.serve("/0.1.0.json", 200, "{}");
        server.publish_for_another_computer("0.3.0");
        server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
        server.publish("0.0.1", OLD_FILE, OLD_SIGNATURE);
        let other = server.routes.lock().unwrap()["/0.0.1.json"].clone();
        server.serve("/0.0.2.json", other.0, other.1);
        let known = Mutex::default();

        assert_eq!(list(&server, &known), answer(&["0.2.0"], &[]));
        assert_eq!(
            *known.lock().unwrap(),
            BTreeMap::from([(version("0.2.0"), true), (version("0.3.0"), false)])
        );
        assert_eq!(
            server.paths(),
            [
                "/releases",
                "/0.3.0.json",
                "/0.2.0.json",
                "/0.1.0.json",
                "/0.0.2.json"
            ]
        );

        server.requests.lock().unwrap().clear();
        assert_eq!(list(&server, &known), answer(&["0.2.0"], &[]));
        // What is certain is not asked again.
        assert_eq!(server.paths(), ["/releases", "/0.1.0.json", "/0.0.2.json"]);
    }

    #[test]
    fn a_release_without_update_information_is_left_out() {
        let server = Server::start();
        let releases = [
            ("v0.3.0", "latest.json.sig"),
            ("v0.2.0", "latest.json"),
            ("v0.1.0", "Latest.json"),
        ];
        server.serve("/releases", 200, release_list_with(&releases));
        server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);

        assert_eq!(list(&server, &Mutex::default()), answer(&["0.2.0"], &[]));
        // The others are not asked for.
        assert_eq!(server.paths(), ["/releases", "/0.2.0.json"]);
    }

    #[test]
    fn a_version_whose_information_does_not_arrive_is_only_missing() {
        // The list says that it is there, so even 404 is not an answer.
        for status in [429, 503, 404] {
            let server = Server::start();
            let tags = ["v0.3.0", "v0.2.0", "v0.1.0"];
            server.serve("/releases", 200, release_list(&tags));
            server.publish("0.3.0", NEW_FILE, NEW_SIGNATURE);
            server.serve("/0.2.0.json", status, "");
            server.publish("0.1.0", OLD_FILE, OLD_SIGNATURE);
            let known = Mutex::default();

            assert_eq!(
                list(&server, &known),
                answer(&["0.3.0", "0.1.0"], &["0.2.0"]),
                "{status}"
            );

            // The next time only what is missing is asked for.
            server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
            server.requests.lock().unwrap().clear();
            assert_eq!(
                list(&server, &known),
                answer(&["0.3.0", "0.2.0", "0.1.0"], &[]),
                "{status}"
            );
            assert_eq!(server.paths(), ["/releases", "/0.2.0.json"]);
        }
    }

    #[test]
    fn the_list_stops_when_the_network_fails_twice() {
        let server = Server::start();
        let tags = ["v0.5.0", "v0.4.0", "v0.3.0", "v0.2.0", "v0.1.0", "v0.0.1"];
        server.serve("/releases", 200, release_list(&tags));
        for number in ["0.5.0", "0.3.0", "0.1.0"] {
            server.publish(number, NEW_FILE, NEW_SIGNATURE);
        }
        server.serve("/0.4.0.json", 0, "");
        server.serve("/0.2.0.json", 0, "");
        let known = Mutex::<BTreeMap<Version, bool>>::default();

        // It was read before, so it needs no network.
        known.lock().unwrap().insert(version("0.0.1"), true);

        assert_eq!(
            list(&server, &known),
            answer(&["0.5.0", "0.3.0", "0.0.1"], &["0.4.0", "0.2.0", "0.1.0"])
        );
        assert_eq!(
            *known.lock().unwrap(),
            BTreeMap::from(["0.5.0", "0.3.0", "0.0.1"].map(|number| (version(number), true)))
        );
        assert!(!server.paths().contains(&"/0.1.0.json".to_string()));
    }

    #[test]
    fn a_refused_version_list_is_unreachable() {
        let server = Server::start();
        // What GitHub answers when the hourly limit is reached.
        server.serve(
            "/releases",
            403,
            r#"{"message": "API rate limit exceeded"}"#,
        );

        assert_eq!(
            list(&server, &Mutex::default()),
            Err(FetchProblem::Unreachable)
        );
        let head = server.requests.lock().unwrap()[0].to_lowercase();
        assert!(head.contains("user-agent: app-launcher\r\n"), "{head}");
        assert!(
            head.contains("accept: application/vnd.github+json\r\n"),
            "{head}"
        );
    }

    /// Like `find_own`, from a local server. The running launcher is 0.1.0, whatever the real
    /// version is, because the signed files of the tests have fixed versions.
    fn find_own_at(url: Url) -> Result<Option<(Version, Update)>, FetchProblem> {
        let mut context = crate::context();
        context.package_info_mut().version = version("0.1.0");
        let app = app_with(context);
        let builder = updater(app.handle()).unwrap();
        block_on(newer(
            builder.endpoints(vec![url]).unwrap().pubkey(PUBKEY.trim()),
        ))
    }

    #[test]
    fn a_newer_launcher_is_found_and_downloaded() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);
        let mut last = None;

        let (found, update) = find_own_at(url).unwrap().unwrap();
        let file = block_on(download_own(&update, |received, total| {
            last = Some((received, total));
        }));

        assert_eq!(found, version("0.2.0"));
        assert_eq!(file.as_deref(), Ok(NEW_FILE));
        let length = NEW_FILE.len() as u64;
        assert_eq!(last, Some((length, Some(length))));
        for head in server.requests.lock().unwrap().iter() {
            let head = head.to_lowercase();
            assert!(head.contains("user-agent: app-launcher\r\n"), "{head}");
        }
    }

    #[test]
    fn the_same_or_an_older_launcher_is_no_update() {
        for announced in ["0.1.0", "0.0.9"] {
            let server = Server::start();
            let url = server.publish(announced, OLD_FILE, OLD_SIGNATURE);

            assert!(matches!(find_own_at(url), Ok(None)), "{announced}");
        }
    }

    #[test]
    fn a_launcher_for_another_computer_is_no_update() {
        let server = Server::start();
        let url = server.publish_for_another_computer("0.2.0");

        assert!(matches!(find_own_at(url), Ok(None)));
    }

    #[test]
    fn a_launcher_signed_for_another_version_is_refused() {
        let server = Server::start();
        let url = server.publish("0.2.0", OLD_FILE, OLD_SIGNATURE);

        let (_, update) = find_own_at(url).unwrap().unwrap();

        assert_eq!(
            block_on(download_own(&update, |_, _| {})),
            Err(FetchProblem::BadSignature)
        );
    }

    #[test]
    fn a_launcher_without_a_release_is_a_failed_check() {
        let server = Server::start();

        assert_eq!(
            find_own_at(server.url("/latest.json")).err(),
            Some(FetchProblem::Unreachable)
        );
    }

    #[test]
    fn the_launcher_is_never_fetched_without_https() {
        let server = Server::start();
        let url = server.publish("0.2.0", NEW_FILE, NEW_SIGNATURE);

        HTTPS_ONLY_ANSWERS.set([true].into());

        assert_eq!(find_own_at(url).err(), Some(FetchProblem::Unreachable));
        assert!(server.paths().is_empty(), "{:?}", server.paths());
    }
}
