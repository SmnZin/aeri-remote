mod genres;
mod protocol;
mod server;
mod upstream;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use qrcode::render::unicode;
use qrcode::QrCode;
use tokio::net::TcpListener;

const DEFAULT_PORT: u16 = 8765;
const DEFAULT_BIND: &str = "0.0.0.0";
const DEFAULT_UPSTREAM: &str = "ws://127.0.0.1:26540";
const TOKEN_FILE: &str = "aeri-remote-token.txt";

struct Config {
    bind: IpAddr,
    port: u16,
    upstream: String,
    token: Option<String>,
    no_auth: bool,
    history_db: Option<PathBuf>,
    exit_with_aeri: bool,
}

fn print_help() {
    println!(
        "\
aeri-remote — Control remoto liviano para Aeri (ytm-rs) desde tu iPhone

Uso:
  aeri-remote [OPCIONES]

Opciones:
  --port <N>          Puerto HTTP/WS (por defecto: {DEFAULT_PORT}, env: AERI_REMOTE_PORT)
  --bind <IP>         Dirección de escucha (por defecto: {DEFAULT_BIND}, env: AERI_REMOTE_BIND)
  --upstream <URL>    WebSocket de Aeri (por defecto: {DEFAULT_UPSTREAM}, env: AERI_UPSTREAM)
  --history-db <RUTA> Ruta a data/history.db de Aeri (env: AERI_HISTORY_DB)
  --exit-with-aeri    Cerrarse solo cuando Aeri se cierre (ideal en segundo plano)
  --token <TEXTO>     PIN/token personalizado (env: AERI_REMOTE_TOKEN)
  --no-auth           Desactivar token (solo para red local de confianza)
  -h, --help          Mostrar esta ayuda"
    );
}

fn parse_args() -> Result<Option<Config>, String> {
    let mut bind: IpAddr = std::env::var("AERI_REMOTE_BIND")
        .unwrap_or_else(|_| DEFAULT_BIND.to_owned())
        .parse()
        .map_err(|e| format!("AERI_REMOTE_BIND inválido: {e}"))?;

    let mut port: u16 = match std::env::var("AERI_REMOTE_PORT") {
        Ok(v) if !v.trim().is_empty() => v
            .trim()
            .parse()
            .map_err(|e| format!("AERI_REMOTE_PORT inválido: {e}"))?,
        _ => DEFAULT_PORT,
    };

    let mut upstream = std::env::var("AERI_UPSTREAM")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPSTREAM.to_owned());

    let mut token = std::env::var("AERI_REMOTE_TOKEN")
        .ok()
        .filter(|v| !v.trim().is_empty());

    let mut no_auth = false;
    let mut exit_with_aeri = false;
    let mut history_db = std::env::var("AERI_HISTORY_DB")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from);

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(None);
            }
            "--no-auth" => {
                no_auth = true;
            }
            "--exit-with-aeri" => {
                exit_with_aeri = true;
            }
            "--history-db" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Falta valor para --history-db".to_owned())?;
                history_db = Some(PathBuf::from(val));
            }
            "--port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Falta valor para --port".to_owned())?;
                port = val
                    .parse()
                    .map_err(|e| format!("Puerto inválido '{val}': {e}"))?;
            }
            "--bind" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Falta valor para --bind".to_owned())?;
                bind = val
                    .parse()
                    .map_err(|e| format!("IP inválida '{val}': {e}"))?;
            }
            "--upstream" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Falta valor para --upstream".to_owned())?;
                if !val.starts_with("ws://") && !val.starts_with("wss://") {
                    return Err(format!(
                        "--upstream debe empezar con ws:// o wss:// (recibido '{val}')"
                    ));
                }
                upstream = val;
            }
            "--token" => {
                let val = args
                    .next()
                    .ok_or_else(|| "Falta valor para --token".to_owned())?;
                let trimmed = val.trim().to_owned();
                if trimmed.is_empty() {
                    return Err("--token no puede estar vacío".to_owned());
                }
                token = Some(trimmed);
            }
            other => {
                return Err(format!(
                    "Opción desconocida: {other}. Usa --help para ver las opciones."
                ));
            }
        }
    }

    Ok(Some(Config {
        bind,
        port,
        upstream,
        token,
        no_auth,
        history_db,
        exit_with_aeri,
    }))
}

fn token_file_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join(TOKEN_FILE);
        }
    }
    PathBuf::from(TOKEN_FILE)
}

fn generate_token() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut out = String::with_capacity(12);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();

    for i in 0..12u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u32(pid);
        h.write_u64(i);
        let idx = (h.finish() as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn resolve_token(cfg: &Config) -> Option<String> {
    if cfg.no_auth {
        return None;
    }
    if let Some(custom) = &cfg.token {
        return Some(custom.clone());
    }

    let path = token_file_path();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }

    let fresh = generate_token();
    if std::fs::write(&path, format!("{fresh}\n")).is_ok() {
        println!("Token guardado en {}", path.display());
    } else if std::fs::write(TOKEN_FILE, format!("{fresh}\n")).is_ok() {
        println!("Token guardado en ./{TOKEN_FILE}");
    }
    Some(fresh)
}

fn print_banner(
    url: &str,
    bind: IpAddr,
    port: u16,
    upstream: &str,
    token: Option<&str>,
    history_info: &(Option<String>, usize),
) {
    println!();
    println!("╔══════════════════════════════════════════════════════╗");
    println!("║          Aeri Remote (Control para iPhone)           ║");
    println!("╚══════════════════════════════════════════════════════╝");
    println!();
    println!("  Escuchando en : http://{bind}:{port}");
    println!("  Aeri local    : {upstream}");
    match &history_info.0 {
        Some(p) => println!("  Historial DB  : {} canciones ({p})", history_info.1),
        None => println!("  Historial DB  : no encontrada (usa --history-db <ruta>)"),
    }
    match token {
        Some(t) => println!("  Token (PIN)   : {t}"),
        None => println!("  Token (PIN)   : desactivado (--no-auth)"),
    }
    println!();
    println!("  Abre o escanea con tu iPhone 13 Pro:");
    println!("  {url}");
    println!();

    if let Ok(code) = QrCode::new(url.as_bytes()) {
        let rendered = code
            .render::<unicode::Dense1x2>()
            .dark_color(unicode::Dense1x2::Light)
            .light_color(unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build();
        println!("{rendered}");
        println!();
    }

    println!("  Recuerda activar en Aeri / ytm-rs 0.5.0:");
    println!("  Configuración → Conexiones → Stream Deck");
    println!();
    println!("  Tip iPhone: en Safari toca Compartir → Agregar a inicio.");
    println!("  Presiona Ctrl+C para salir.");
    println!();
}

async fn watch_aeri_exit(mut sub: tokio::sync::watch::Receiver<protocol::BridgeEvent>) {
    // Wait until Aeri connects at least once (so startup time doesn't trigger exit).
    loop {
        if sub.borrow().connected {
            break;
        }
        if sub.changed().await.is_err() {
            return;
        }
    }

    // Once connected, exit if Aeri stays disconnected for 5 seconds straight
    // (short grace window covers Aeri auto-updates/restarts).
    loop {
        while sub.borrow().connected {
            if sub.changed().await.is_err() {
                return;
            }
        }
        let grace = tokio::time::sleep(std::time::Duration::from_secs(5));
        tokio::pin!(grace);
        loop {
            tokio::select! {
                _ = &mut grace => {
                    return;
                }
                changed = sub.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if sub.borrow().connected {
                        break;
                    }
                }
            }
        }
    }
}

async fn shutdown_signal(auto_exit: Option<tokio::sync::watch::Receiver<protocol::BridgeEvent>>) {
    match auto_exit {
        Some(sub) => {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = watch_aeri_exit(sub) => {}
            }
        }
        None => {
            let _ = tokio::signal::ctrl_c().await;
            println!("\nCerrando aeri-remote...");
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let cfg = match parse_args() {
        Ok(Some(c)) => c,
        Ok(None) => return,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    let token = resolve_token(&cfg);
    let genres = genres::GenreStore::load(cfg.history_db.clone());
    let history_info = genres.history_status();
    let addr = SocketAddr::new(cfg.bind, cfg.port);

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Error: no se pudo abrir {addr}: {e}");
            std::process::exit(1);
        }
    };

    let display_ip = if cfg.bind.is_unspecified() {
        local_ip_address::local_ip()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|_| "127.0.0.1".to_owned())
    } else {
        cfg.bind.to_string()
    };

    let url = match &token {
        Some(t) => format!("http://{display_ip}:{}/?token={t}", cfg.port),
        None => format!("http://{display_ip}:{}/", cfg.port),
    };

    if !cfg.exit_with_aeri {
        print_banner(
            &url,
            cfg.bind,
            cfg.port,
            &cfg.upstream,
            token.as_deref(),
            &history_info,
        );
    }

    let upstream = upstream::spawn_upstream(cfg.upstream);
    let auto_exit = cfg.exit_with_aeri.then(|| upstream.subscribe());
    let app = server::router(server::AppState {
        upstream,
        token,
        genres,
    });

    if let Err(e) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(auto_exit))
    .await
    {
        eprintln!("Error en el servidor HTTP: {e}");
        std::process::exit(1);
    }
}
