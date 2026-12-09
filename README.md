<div align="center">
  <img src="./Icon.webp" alt="API Rust Logo" width="96" height="96" />
  <h1>API Rust</h1>
  <p><strong>Cliente API local 100% Rust nativo, multi-protocolo, sin CORS y acelerado por GPU.</strong></p>
  <p>
    Alternativa ultraligera Open Source a Postman y Bruno — sin Electron, sin WebView, sin cuentas en la nube y con costo $0 de infraestructura.
  </p>

  <p>
    <img src="https://img.shields.io/badge/Rust-100%25-orange?logo=rust" alt="Rust" />
    <img src="https://img.shields.io/badge/UI-GPUI%20(GPU)-blue" alt="GPUI" />
    <img src="https://img.shields.io/badge/Storage-SQLite%20WAL%20%2B%20FTS5%20%2B%20Zstd-green" alt="SQLite" />
    <img src="https://img.shields.io/badge/License-MIT-lightgrey" alt="MIT License" />
  </p>
</div>

---

## ¿Por qué API Rust?

* **Velocidad nativa y bajo consumo:** Compilado 100% en Rust con renderizado directo por GPU (**GPUI** — DirectX 11 / Metal / Vulkan). Sin motores Chromium embebidos.
* **Cero CORS:** Las peticiones salen desde sockets nativos del sistema operativo (`Tokio` + `reqwest` + `tokio-tungstenite` + `tonic`), permitiendo probar `localhost`, redes privadas, proxies y certificados SSL autofirmados.
* **Modo Consultas Rápidas (Spotlight-first):** Abre como una barra minimalista (`880 × 54 px`) invocable con `Alt + Space` y bandeja del sistema (`tray-icon`). Expande el panel completo o el detalle de respuesta con un clic (`⊞` / `Ctrl + E`).
* **Local-First y privacidad por diseño:** Historial, colecciones y entornos viven en un único archivo SQLite (`data.db`) en tu equipo. Las credenciales (Bearer, Basic, API Key, OAuth2) **nunca se guardan en texto plano** — se almacenan en el llavero nativo del SO (`Windows Credential Manager`, `macOS Keychain`, `Linux Secret Service`).

---

## Características Principales

### Motor Multi-Protocolo (`core-net`)
* **HTTP / REST:** `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, query params, headers, cookies, redirects, `JSON`, `Form-URL`, `Form-Data` (con subida de archivos usando `@ruta/al/archivo`), `Raw` y `Binary`.
* **GraphQL:** Soporte de `query`, `variables`, `operationName` e introspección de esquemas.
* **WebSockets y SSE en vivo:** Consola de streaming en tiempo real (enviar/recibir mensajes WebSocket y eventos Server-Sent Events).
* **gRPC:** Transporte HTTP/2 nativo con `tonic`.
* **Aserciones y encadenamiento:** Reglas declarativas (`status == 200`, `body.status == ok`, `latency_ms < 500`, `header.content-type contains json`) + extractores JSONPath (`$.auth.token → access_token`) que inyectan valores automáticamente en tus variables `{{var}}`.
* **Collection Runner:** Ejecuta colecciones completas en secuencia con reporte de tiempos y resultados `✓ / ✕`.
* **Red avanzada:** Toggle de certificados SSL autofirmados, timeout configurable y soporte de proxy HTTP/SOCKS.

### Interfaz Nativa GPUI (`app-ui`)
* **Diseño profesional minimalista:** Bordes afilados (`2px`), botones sin fondos redundantes (solo texto e íconos), colores semánticos en métodos HTTP y badge sólido exclusivo para el código de respuesta (`200 OK`, `405`, `500`).
* **Múltiples pestañas de peticiones:** Abre varios endpoints en paralelo (`Ctrl + T`).
* **Selección real de texto en el buscador:** Arrastra con el mouse para subrayar, doble clic para seleccionar todo, `Ctrl + A / C / X / V`.
* **Pegado inteligente de `cURL`:** Pega un comando `curl ...` en la barra de URL y se importa automáticamente método, URL, headers y body.
* **Visor de respuesta en 2 niveles:** Resumen inmediato (`Status · ms · KB · Formato`) + detalle desplegable (`Body` con scroll, `Ctrl + F`, pretty/minify `{}` y copiar `⎘`, `Headers`, `Cookies`, `Timeline`, `Tests` y `Code Snippets`).
* **Historial tabular inteligente:** Paginación de 20 registros por página, búsqueda instantánea FTS5, selección múltiple, borrado individual o total (**Borrar todos**) con confirmación y notificación **Deshacer (10s)**.

### Persistencia y Portabilidad (`core-db` y `core-export`)
* **SQLite optimizado:** `WAL`, `synchronous = NORMAL`, índice Full-Text Search **FTS5** (< 2 ms) y compresión **Zstd** en cuerpos de respuesta.
* **Generador de Code Snippets:** Exporta cualquier petición a `cURL`, `fetch (JS)`, `Rust (reqwest)`, `Go (net/http)` y `Python (requests)`.
* **Importación / Exportación:** `cURL`, Postman Collection v2.1 JSON, OpenAPI 3.x (JSON/YAML) y formato **Git-First YAML** por carpeta (estilo Bruno).

---

## Arquitectura del Workspace

```text
API_RUST/
├── Cargo.toml                  # Cargo Workspace root
├── Icon.webp                   # Ícono nativo (embebido en .exe, ventana, taskbar y tray)
├── Docs/
│   ├── Architecture.md         # Fuente de verdad técnica
│   └── Progress.md             # Checklist y logs de desarrollo
├── crates/
│   ├── core-db/                # SQLite WAL, FTS5, Zstd, keyring-rs
│   ├── core-net/               # HTTP, GraphQL, WS, SSE, gRPC, Assertions, Runner
│   ├── core-export/            # cURL, Snippets, Postman v2.1, OpenAPI 3.x, Git-First YAML
│   └── app-ui/                 # Binario nativo GPUI + tray-icon + global-hotkey
└── .github/workflows/
    └── release.yml             # CI/CD compilación cruzada (Windows, macOS, Linux)
```

---

## Inicio Rápido (Compilación Local)

### Requisitos
* [Rust](https://rustup.rs/) (toolchain estable `1.89+` / Cargo)
* **Windows:** MSVC Build Tools (incluido con Visual Studio Build Tools)
* **Linux:** `libxcb1-dev libxkbcommon-dev libwayland-dev libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev libssl-dev pkg-config`

### Ejecutar en desarrollo
```bash
cargo run --bin api-rust
```

### Compilar binario optimizado (Release)
```bash
cargo build --release --bin api-rust
```
El ejecutable quedará en `target/release/api-rust.exe` (Windows) o `target/release/api-rust` (macOS/Linux).

### Ejecutar pruebas
```bash
cargo test --workspace
```

---

## Atajos de Teclado

| Atajo | Acción |
|---|---|
| `Alt + Space` | Invocar / enfocar ventana desde cualquier app (atajo global) |
| `Enter` | Enviar petición (en barra URL) / Enviar mensaje (en WebSocket) |
| `Ctrl + E` | Alternar **Modo Consultas Rápidas** ↔ **Modo Completo** |
| `Ctrl + T` | Abrir nueva pestaña de petición |
| `Ctrl + S` | Guardar petición en la colección activa |
| `Ctrl + F` | Buscar dentro del cuerpo de la respuesta |
| `Ctrl + V` | Pegar URL o importar comando `cURL` automáticamente |
| `Esc` | Cerrar dropdowns, historial, detalle o volver a modo compacto |

---

## Licencia

Distribuido bajo licencia **MIT**. Consulta el archivo [LICENSE](./LICENSE) para más detalles.
