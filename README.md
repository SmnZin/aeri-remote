# Aeri Remote

Control remoto liviano en **Rust** con interfaz web móvil (**PWA**) embebida para controlar **[Aeri (`ytm-rs` v0.5.0+)](https://github.com/grapedjuice/ytm-rs)** en **Windows 11** desde tu **iPhone** (diseñado y probado en iPhone 13 Pro).

> Sin Electron, sin dependencias externas y sin modificar ni recompilar `ytm-rs`. Un solo ejecutable principal de **~2 MB** y un lanzador silencioso de **~325 KB**.

---

## Arquitectura

```text
[ iPhone (Safari / PWA) ]  <── Wi-Fi local (HTTP + WS) ──>  [ aeri-remote.exe ]  <── ws://127.0.0.1:26540 ──>  [ Aeri / ytm-rs.exe ]
                                                                   │
                                                                   └── (solo lectura) ──> data/history.db
```

- **[aeri-remote.exe](src/main.rs):** puente HTTP/WebSocket en `axum` + `tokio` monohilo (`current_thread`), sirve la PWA embebida, imprime un QR en consola al abrirse, persiste tu token y lee `history.db` en modo solo lectura (`query_only = ON`).
- **[aeri-launcher.exe](src/launcher.rs):** ejecutable Windows (`windows_subsystem = "windows"`) que abre tu `ytm-rs.exe` portable junto a `aeri-remote.exe` **sin ventana de terminal**, detecta `data\history.db` y cierra el puente automáticamente cuando cierras Aeri.

---

## Funciones principales

- **Control completo en tiempo real:** Play/Pausa, anterior, siguiente, **↺ Inicio**, **−10 s / +10 s**, barra de progreso interactiva (*seek*) con interpolación local, volumen/silencio, aleatorio, repetir (`off` / `all` / `one`), Me gusta / No me gusta.
- **Cola (*A continuación*):** salta a cualquier tema, muévelo arriba/abajo/siguiente, quítalo o pega enlaces de YouTube / YouTube Music para encolarlos (extrae el ID automáticamente).
- **Randomizer de géneros con rueda radial estilo GTA:**
  - **Toque corto en `Azar`:** elige un tema de un **género distinto** al último (limpia la cola antigua detrás del nuevo tema antes de saltar para que Aeri dispare automáticamente una radio nueva de ese estilo).
  - **Mantener presionado `Azar` (~310 ms):** abre una **rueda radial SVG** con tus géneros + **Historial** (`history.db`). Desliza tu dedo al sector deseado y suelta; soltar en el centro cancela.
  - **Guardado en 1 toque (ícono de etiqueta):** agrega o quita la canción actual de cualquier género, revisa/elimina canciones o crea géneros nuevos con color personalizado (`aeri-remote-genres.json`).
- **UI optimizada para iPhone OLED:** ajuste de borde a borde (`viewport-fit=cover` + *safe areas*), fondo difuminado con opción **OLED** negro puro (`#000000`) para usar desde la cama con luz apagada.
- **Emparejamiento persistente sin fricción:** cookie `HttpOnly` de 1 año + `manifest.webmanifest` dinámico con `start_url` autenticado para que el ícono en la pantalla de inicio nunca vuelva a pedir el token.
- **Listo para Atajos de iOS y Siri:** endpoints `POST` simples protegidos por tu token.

---

## Instalación rápida (Windows 11 + Aeri / `ytm-rs` portable)

### 1. Activar el control local en Aeri
1. Abre tu **Aeri / `ytm-rs.exe` portable** (`v0.5.0` o superior).
2. Ve a **Configuración → Conexiones**.
3. Activa **Stream Deck** *(abre `ws://127.0.0.1:26540` localmente en tu PC)*.
4. *(Recomendado para el Randomizer)*: mantén **Reproducción automática (Autoplay)** activada y **Repetir Todo** desactivado para que Aeri genere una radio nueva al cambiar de género.

### 2. Descargar y vincular tu iPhone (una sola vez)
1. Descarga **`aeri-remote-windows.zip`** desde la sección **[Releases](../../releases)** y descomprímelo.
2. Pon **`aeri-remote.exe`** y **`aeri-launcher.exe`** en la misma carpeta que tu `ytm-rs.exe` portable *(o crea un archivo `aeri-launcher.txt` de una línea con la ruta completa a tu `ytm-rs.exe`)*.
3. Ejecuta **`aeri-remote.exe`** una vez para ver el **código QR** en consola.
   - Si Windows Defender Firewall pregunta, marca **Redes privadas** (o ejecuta en PowerShell como Administrador):
     ```powershell
     New-NetFirewallRule -DisplayName "Aeri Remote" -Direction Inbound -Protocol TCP -LocalPort 8765 -Profile Private -Action Allow
     ```
4. Escanea el QR con la cámara de tu iPhone (en el mismo Wi-Fi).
5. En Safari toca **Compartir → Agregar a pantalla de inicio**.
   - Tu token queda guardado en `aeri-remote-token.txt` (PC) y en el ícono/cookie del iPhone: **no volverá a pedirlo**.

### 3. Uso diario sin ventana de terminal (`aeri-launcher.exe`)
1. Cierra la ventana de `aeri-remote.exe`.
2. Abre **`aeri-launcher.exe`** (puedes crear un acceso directo en el Escritorio, Barra de tareas o `shell:startup` y cambiarle el ícono por el de `ytm-rs.exe`).
3. Desde ahora:
   - Se abre Aeri normal + `aeri-remote.exe` oculto en segundo plano (sin consola).
   - Se detecta `data\history.db` automáticamente.
   - Cuando cierras Aeri, `aeri-remote.exe` se cierra solo (y si Aeri se reinicia/actualiza, `--exit-with-aeri` da 5 s de margen antes de salir).

> Cuando necesites volver a ver el QR o el token (por ejemplo, para añadir otro teléfono), simplemente abre `aeri-remote.exe` directamente.

---

## Randomizer de géneros y `history.db`

- Los géneros se guardan en **`aeri-remote-genres.json`** junto a `aeri-remote.exe` (incluye 6 géneros iniciales editables: *Drum & Bass*, *Rock Chileno*, *Trap / Rap*, *Electrónica*, *Chill / Lo-Fi* y *Otros*).
- `aeri-remote.exe` busca **`history.db`** automáticamente en:
  - `data/history.db` junto al ejecutable (o junto a `ytm-rs.exe` al usar `aeri-launcher.exe`),
  - `%APPDATA%\Aeri\data\history.db` / `%APPDATA%\ytm-rs\data\history.db`,
  - `%LOCALAPPDATA%\Aeri\data\history.db` / `%LOCALAPPDATA%\ytm-rs\data\history.db`.
- Si tu portable está en otra ubicación y ejecutas `aeri-remote.exe` directo, puedes indicar la ruta con `--history-db "C:\ruta\a\data\history.db"`.

---

## Atajos de iOS y Siri

Todas las rutas aceptan el token por query (`?token=TU_TOKEN`), cabecera `Authorization: Bearer TU_TOKEN` o cookie `aeri_token`.

| Acción | Método y endpoint |
|---|---|
| Play / Pausa | `POST /api/toggle` |
| Siguiente canción | `POST /api/next` |
| Canción anterior | `POST /api/prev` |
| Volver al inicio (`seek: 0`) | `POST /api/restart` |
| Subir volumen | `POST /api/volume-up` |
| Bajar volumen | `POST /api/volume-down` |
| Cambiar de género al azar | `POST /api/randomize` *(opcional JSON: `{"genre_id":"rock-chileno"}`)* |
| Estado actual | `GET /api/state` |
| Comando crudo de Aeri | `POST /api/cmd` *(JSON del protocolo de Aeri)* |
| Listar géneros y canciones | `GET /api/genres` |
| Crear género | `POST /api/genres` *(`{"name":"Synthwave","color":"#00d4ff"}`)* |
| Eliminar género | `DELETE /api/genres/{id}` |
| Guardar canción en género | `POST /api/genres/{id}/tracks` *(`{"current":true}` o `{"id":"...","title":"..."}`)* |
| Quitar canción de género | `DELETE /api/genres/{id}/tracks/{track_id}` |

En la app **Atajos (Shortcuts)** de iOS:
1. Nuevo atajo → acción **Obtener contenido de URL**.
2. URL: `http://IP_DE_TU_PC:8765/api/toggle?token=TU_TOKEN`.
3. *Mostrar más* → Método: **POST**.
4. Guárdalo con un nombre natural (ej. *"Pausar música del PC"* o *"Cambia el género en el PC"*).

---

## Opciones de línea de comandos (`aeri-remote`)

```text
--port <N>          Puerto HTTP/WS (por defecto: 8765, env: AERI_REMOTE_PORT)
--bind <IP>         Dirección de escucha (por defecto: 0.0.0.0, env: AERI_REMOTE_BIND)
--upstream <URL>    WebSocket de Aeri (por defecto: ws://127.0.0.1:26540, env: AERI_UPSTREAM)
--history-db <RUTA> Ruta a data/history.db de Aeri (env: AERI_HISTORY_DB)
--exit-with-aeri    Cerrarse solo cuando Aeri se cierre (ideal en segundo plano)
--token <TEXTO>     PIN/token personalizado (env: AERI_REMOTE_TOKEN)
--no-auth           Desactivar token (solo para red local de confianza)
-h, --help          Mostrar ayuda
```

---

## Compilar desde el código fuente

Requiere **Rust** (`winget install Rustlang.Rustup` en Windows, con MSVC C++ Build Tools).

```bash
# Compilar en release (genera aeri-remote y aeri-launcher)
cargo build --release

# Ejecutar pruebas y clippy
cargo test
cargo clippy --all-targets -- -D warnings
```

Los binarios quedarán en `target/release/`.

### Compilación cruzada Linux → Windows (`x86_64-pc-windows-gnu`)

```bash
sudo apt-get install mingw-w64
rustup target add x86_64-pc-windows-gnu
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
cargo build --release --target x86_64-pc-windows-gnu
```

---

## Estructura del proyecto

```text
.
├── assets/
│   ├── icon.svg                # Ícono de la PWA
│   ├── index.html              # Interfaz móvil OLED + rueda radial estilo GTA
│   └── manifest.webmanifest    # Manifiesto base PWA
├── src/
│   ├── main.rs                 # CLI, token persistente, QR y auto-cierre (--exit-with-aeri)
│   ├── launcher.rs             # Lanzador silencioso para Windows (aeri-launcher.exe)
│   ├── upstream.rs             # Cliente WebSocket autorreconectable hacia Aeri
│   ├── server.rs               # Servidor axum, auth (token/Bearer/cookie), API y salto inteligente
│   ├── protocol.rs             # Esquema wire de Aeri v0.5.0 y extracción de IDs de YouTube
│   └── genres.rs               # Géneros persistentes + lectura solo-lectura de history.db
├── Cargo.toml
├── Cargo.lock
└── LICENSE
```

---

## Licencia

[MIT](LICENSE)
