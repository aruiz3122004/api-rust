# Arquitectura Técnica: Cliente API Local 100% Rust Nativo

Documento de arquitectura base para una aplicación Open Source, ligera y de ejecución local enfocada en pruebas de APIs multi-protocolo (HTTP, GraphQL, WebSockets, SSE, gRPC) sin restricciones de CORS y con costo $0 de infraestructura.

---

## 1. Principios de Diseño

* **Velocidad total y bajo consumo:** Ejecución nativa en Rust sin motores de navegador embebidos (sin Electron ni WebView). Objetivo: ~10–25 MB de RAM en segundo plano y apertura de ventana en < 50 ms.
* **Cero CORS:** Todas las peticiones salen directamente desde sockets nativos del sistema operativo, permitiendo probar `localhost`, IPs privadas y certificados autofirmados.
* **Local-First y costo $0:** Historial, colecciones y configuraciones almacenadas en el equipo del usuario; distribución y actualizaciones mediante GitHub Releases.
* **Flujo minimalista tipo buscador:** Interfaz flotante invocable por atajo global, optimizada para teclado y con respuesta en dos niveles (resumen inmediato + detalle desplegable).

---

## 2. Diagrama de Arquitectura (Plain Text)

```text
========================================================================
                 ARQUITECTURA 100% RUST NATIVO (LOCAL)
========================================================================

[ SISTEMA OPERATIVO: Windows / macOS / Linux ]
   ├── tray-icon (Ícono persistente en bandeja del sistema)
   └── global-hotkey (Atajo global: ej. Alt + Space)
            │
            ▼ (Muestra / oculta ventana en < 50 ms)
┌──────────────────────────────────────────────────────────────────────┐
│ 1. CAPA DE INTERFAZ (GPUI + gpui-component / gpui-kit)               │
│    • Ventana flotante sin bordes, renderizada por GPU (DX11/Metal/VK)│
│    • Barra superior: [Protocolo] [Método] [URL / Buscador] [Enviar]  │
│    • Pestañas compactas: Params | Headers | Auth | Body              │
│    • Respuesta en 2 niveles:                                         │
│        1) Cabecera resumida: [200 OK] [120ms] [1.8 KB] [JSON]        │
│        2) Desplegable: Body (Tree-sitter) | Headers | Cookies | Time │
└──────────────────────────────────┬───────────────────────────────────┘
                                   │ Canales async (flume / tokio::mpsc)
                                   ▼
┌──────────────────────────────────────────────────────────────────────┐
│ 2. MOTOR DE RED MULTI-PROTOCOLO (Tokio Async Runtime - Cero CORS)    │
│    Trait unificado: ProtocolClient::execute(Request) -> Response     │
│    ├── HTTP/1.1, HTTP/2, HTTP/3 : curl-rust (libcurl) o reqwest      │
│    │     ↳ Métricas reales: DNS, TCP, TLS, TTFB, Descarga, Peso      │
│    ├── GraphQL                  : sobre HTTP + query/variables       │
│    ├── WebSocket / SSE          : tokio-tungstenite / reqwest-events │
│    └── gRPC                     : tonic                              │
└──────────────────────────────────┬───────────────────────────────────┘
                                   │
                                   ▼
┌──────────────────────────────────────────────────────────────────────┐
│ 3. PERSISTENCIA LOCAL (Archivo único + Llavero del SO)               │
│    ├── rusqlite (SQLite embebido en modo WAL + FTS5)                 │
│    │     ↳ Tablas: collections, requests, history, environments      │
│    │     ↳ Compresión Zstd para bodies grandes en historial          │
│    └── keyring-rs (Windows Credential / macOS Keychain / SecretSvc)  │
│          ↳ Almacena API Keys, Bearer Tokens y secretos cifrados      │
└──────────────────────────────────────────────────────────────────────┘
```

---

## 3. Modo en Segundo Plano

* **Proceso residente ligero:** La aplicación inicia minimizada en la bandeja del sistema mediante el crate `tray-icon`.
* **Invocación instantánea:** Escucha un atajo global configurable (ej. `Alt + Space` o `Ctrl + Shift + P`) usando `global-hotkey`.
* **Ahorro de recursos en reposo:** Al presionar `Esc` o perder el foco, la ventana flotante se oculta y suspende el ciclo de renderizado GPU, manteniendo en memoria únicamente el proceso base de Rust (~10–15 MB).

---

## 4. Capa de Interfaz (UI/UX)

### Stack Gráfico
* **Motor:** **GPUI** (aceleración directa por GPU: DirectX 11 en Windows, Metal en macOS, Vulkan/WGPU en Linux).
* **Librería de componentes:** **`gpui-component` (`gpui-kit`)**, que provee más de 75 componentes listos estilo `shadcn/ui`, íconos Lucide y soporte nativo de temas claro/oscuro.

### Componentes clave aplicados al flujo
1. **Buscador y barra de petición (`command` + `combobox`):**
   * Selector de protocolo (`HTTP`, `GraphQL`, `WebSocket`, `SSE`, `gRPC`).
   * Selector de método (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`) con colores sólidos de alto contraste (sin fondos pastel).
   * Campo de URL con autocompletado instantáneo desde el historial (SQLite FTS5).
2. **Configuración de la petición (`tabs`):**
   * Pestañas compactas para `Params`, `Headers`, `Auth` (Bearer, Basic, API Key, OAuth2) y `Body` (JSON, Form-Data, x-www-form-urlencoded, Raw, Binary).
3. **Respuesta en dos niveles (`collapsible` + `badge`):**
   * **Vista colapsada (resumen):** Código de estado (`200 OK`, `400 Bad Request`, `500 Internal Server Error`), tiempo total en ms, tamaño de respuesta y formato detectado.
   * **Vista desplegada:** Visor de código con *Rope* + **Tree-sitter** integrado (formateo y resaltado de JSON/XML/HTML/GraphQL sin congelar la UI incluso en respuestas grandes), pestañas de `Headers`, `Cookies` y `Timeline` de red.
4. **Estados de carga y seguridad de acciones:**
   * **Skeleton Loaders** durante la ejecución de peticiones o carga del historial.
   * **Eliminación segura:** Modal de confirmación antes de borrar peticiones/colecciones + notificación con botón **"Deshacer"** (ventana de 10 segundos con barra regresiva).
   * **Historial tabular:** Tabla virtualizada con paginación de 20 filas por página, filtros interactivos por columna (método, estado, fecha), selección múltiple y acciones masivas (exportar / eliminar).

---

## 5. Motor de Red Multi-Protocolo

Implementado sobre **Tokio** usando el patrón **Strategy** mediante un `trait` común (`ProtocolClient`) para desacoplar cada protocolo de la interfaz:

* **HTTP / REST (`curl-rust` o `reqwest`):**
  * Recomendado `curl-rust` (bindings de `libcurl`) si se requiere telemetría de red exacta estilo Postman: resolución **DNS**, conexión **TCP**, negociación **TLS/SSL**, **TTFB** (Time To First Byte), tiempo de descarga, cadena de redirecciones y detalles del certificado.
* **GraphQL:**
  * Ejecutado sobre el cliente HTTP con soporte dedicado para `query`, `variables`, `operationName` y caché local de esquemas por introspección.
* **WebSockets y SSE:**
  * `tokio-tungstenite` para conexiones bidireccionales con log de mensajes en vivo; `reqwest-eventsource` para Server-Sent Events.
* **gRPC:**
  * `tonic` con soporte para reflexión de servidor o carga local de archivos `.proto`.

---

## 6. Base de Datos Local y Seguridad de Credenciales

Almacenamiento en un único archivo SQLite (`data.db`) ubicado en el directorio estándar del sistema operativo (`directories` crate).

### Optimizaciones obligatorias en SQLite (`rusqlite`)
* `PRAGMA journal_mode = WAL;` — Lecturas y escrituras concurrentes sin bloquear la interfaz.
* `PRAGMA synchronous = NORMAL;` — Alto rendimiento de escritura con seguridad ante fallos.
* **FTS5 (Full-Text Search):** Tabla virtual indexada sobre URL, método y etiquetas para búsquedas en < 2 ms.
* **Compresión Zstd (`zstd` crate):** Comprime los cuerpos de respuesta antes de guardarlos en el historial (reducción de 80–90% en JSON) y aplica un límite configurable de tamaño para evitar que la base de datos crezca sin control.

### Esquema base sugerido

```sql
CREATE TABLE collections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE environments (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    variables_json TEXT NOT NULL -- Solo variables no sensibles
);

CREATE TABLE requests (
    id TEXT PRIMARY KEY,
    collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    protocol TEXT NOT NULL,       -- http, graphql, ws, sse, grpc
    method TEXT NOT NULL,         -- GET, POST, PUT, PATCH, DELETE...
    url TEXT NOT NULL,
    headers_json TEXT,
    auth_config_json TEXT,        -- Referencia a clave en keyring-rs (nunca secreto plano)
    body_blob BLOB,
    updated_at INTEGER NOT NULL
);

CREATE TABLE history (
    id TEXT PRIMARY KEY,
    protocol TEXT NOT NULL,
    method TEXT NOT NULL,
    url TEXT NOT NULL,
    status_code INTEGER,
    duration_ms INTEGER,
    timings_json TEXT,            -- {dns, tcp, tls, ttfb, total}
    response_size_bytes INTEGER,
    response_headers_json TEXT,
    response_body_zstd BLOB,      -- Comprimido con Zstd
    executed_at INTEGER NOT NULL
);

CREATE VIRTUAL TABLE history_fts USING fts5(
    url, method, protocol, content='history', content_rowid='rowid'
);
```

### Secretos y Auth (`keyring-rs`)
* API Keys, Bearer Tokens y contraseñas **nunca se guardan en texto plano en SQLite**.
* Se almacenan en el gestor de credenciales nativo (**Windows Credential Manager**, **macOS Keychain**, **Linux Secret Service**) y SQLite únicamente guarda el identificador de referencia.

---

## 7. Control de Arquitectura e Infraestructura (Costo $0)

### Estructura Modular (Cargo Workspace)
```text
api-client/
├── Cargo.toml              # Workspace root
├── crates/
│   ├── core-net/           # Motor multi-protocolo (HTTP, GraphQL, WS, gRPC)
│   ├── core-db/            # SQLite WAL, migraciones, FTS5, Zstd, keyring-rs
│   ├── core-export/        # Importación/exportación (cURL, OpenAPI, Postman JSON)
│   └── app-ui/             # Binario ejecutable (GPUI + tray-icon + global-hotkey)
└── .github/
    └── workflows/
        └── release.yml     # Compilación cruzada automatizada
```

### Distribución y Ciclo de Vida Open Source
1. **CI/CD gratuito:** **GitHub Actions** compila y empaqueta instaladores nativos en cada tag (`v0.1.0`):
   * Windows: `.msi` / `.exe` portátil
   * macOS: `.dmg` (Apple Silicon e Intel)
   * Linux: `.AppImage` / `.deb`
2. **Actualizaciones sin servidor:** Al iniciar (en segundo plano), la app consulta opcionalmente la API pública de **GitHub Releases** para notificar si existe una nueva versión.
3. **Portabilidad y colaboración sin nube:** Exportación/importación de colecciones en archivos planos (JSON/YAML) listos para versionarse en Git junto con el código de cada proyecto.
4. **Privacidad por diseño:** Cero telemetría obligatoria y cero envío de datos a servidores externos.
