# Progress & Task Tracker — Cliente API Local 100% Rust Nativo

Fuente de verdad: [`Architecture.md`](./Architecture.md)

---

## Checklist de Tareas

### Fase 1: Estructura Base del Workspace
- [x] Inicializar `Cargo.toml` raíz (Cargo Workspace con `core-net`, `core-db`, `core-export`, `app-ui`)
- [x] Configurar estructura de carpetas y manifiestos de cada crate
- [x] Verificar versiones compatibles de crates (`gpui`, `rusqlite`, `reqwest`, `tokio`, `tonic`, `tray-icon`, `global-hotkey`, `keyring`, `zstd`)

### Fase 2: `core-db` — Persistencia Local y Seguridad
- [x] Modelos de dominio (`Collection`, `Environment`, `SavedRequest`, `HistoryEntry`, `AuthConfig`, `NetworkTimings`)
- [x] Conexión SQLite embebida (`rusqlite` bundled) en directorio estándar del SO (`directories`)
- [x] Optimizaciones obligatorias: `PRAGMA journal_mode = WAL;`, `PRAGMA synchronous = NORMAL;`, `PRAGMA foreign_keys = ON;`
- [x] Migraciones y esquema base: tablas `collections`, `environments`, `requests`, `history` y tabla virtual `history_fts` (FTS5) + triggers de sincronización
- [x] Compresión y descompresión Zstd (`zstd`) para `response_body_zstd` con límite configurable
- [x] CRUD completo de colecciones, entornos, peticiones e historial (con paginación de 20 filas, filtros por método/estado/fecha y borrado masivo + soporte para deshacer/restaurar)
- [x] Búsqueda instantánea FTS5 (< 2 ms) para autocompletado de URLs e historial
- [x] Gestión segura de secretos con `keyring-rs` (solo referencias en SQLite, nunca texto plano)
- [x] Tests unitarios e integración de `core-db` (4/4 OK)

### Fase 3: `core-net` — Motor de Red Multi-Protocolo
- [x] Tipos comunes de petición/respuesta (`ApiRequest`, `ApiResponse`, `Protocol`, `HttpMethod`, `RequestBody`, `NetworkTimings`, `CookieInfo`)
- [x] Trait unificado `ProtocolClient` (patrón Strategy) + dispatcher `MultiProtocolClient`
- [x] Cliente HTTP/REST (`reqwest` sobre Tokio, cero CORS, soporte de certificados autofirmados, redirects, cookies, headers, query params, auth Bearer/Basic/API Key/OAuth2, medición de tiempos)
- [x] Cliente GraphQL sobre HTTP (`query`, `variables`, `operationName` + soporte de introspección)
- [x] Cliente WebSocket (`tokio-tungstenite`) con canal bidireccional y log de mensajes en vivo
- [x] Cliente SSE (`reqwest` stream) para eventos en tiempo real
- [x] Cliente gRPC (`tonic`) con transporte HTTP/2 nativo
- [x] Sustitución de variables de entorno (`{{variable}}`) e inyección segura de secretos desde `keyring`
- [x] Tests unitarios y de integración local (servidor mock Tokio) para `core-net` (2/2 OK)

### Fase 4: `core-export` — Importación y Exportación (Portabilidad)
- [x] Exportación/importación de colecciones en JSON y YAML (versionables en Git)
- [x] Exportación e importación de comandos `cURL`
- [x] Importación de colecciones Postman v2.1 JSON
- [x] Importación de especificaciones OpenAPI 3.x (JSON/YAML)
- [x] Tests unitarios de `core-export` (4/4 OK)

### Fase 5: `app-ui` — Interfaz Nativa GPUI + Segundo Plano
- [x] Integración de `tray-icon` (bandeja del sistema) y `global-hotkey` (`Alt + Space`)
- [x] Ventana minimalista tipo buscador con GPUI (`gpui 0.2.2`, DX11/Metal/Vulkan) y soporte de tema claro/oscuro
- [x] Barra superior: selector de protocolo, selector de método con colores sólidos de alto contraste, input de URL con autocompletado FTS5, botón copiar `cURL` y botón Enviar
- [x] Pestañas compactas de configuración: `Params`, `Headers`, `Auth`, `Body`
- [x] Panel de respuesta en dos niveles:
  - [x] Nivel 1 (cabecera resumida): Status badge sólido, tiempo (ms), tamaño, formato detectado
  - [x] Nivel 2 (desplegable): Visor de código con formateo JSON y resaltado, `Headers`, `Cookies`, `Timeline`
- [x] Estados de carga (Skeleton Loader), modal de confirmación de borrado y toast con botón "Deshacer" (10s con barra regresiva)
- [x] Vista de Historial tabular (paginación de 20 filas, búsqueda FTS5, selección múltiple y borrado masivo seguro)
- [x] Verificador opcional de actualizaciones contra GitHub Releases (en segundo plano, sin telemetría)

### Fase 6: CI/CD y Verificación Final
- [x] Crear `.github/workflows/release.yml` para compilación cruzada (Windows, macOS, Linux) en tags `v*`
- [x] Ejecutar `cargo test --workspace` (10/10 tests aprobados) y `cargo build --bin api-rust` (exit code 0)
- [x] Documentar estado final en `Docs/Progress.md`

---

## Logs de Progreso

| Fecha / Hora | Fase | Evento / Detalle |
|---|---|---|
| 2026-12-09 12:07 | Inicio | Lectura completa de `Docs/Architecture.md` y creación de `Docs/Progress.md`. Toolchain verificado: `cargo 1.100.1` / `rustc 1.100.1`. |
| 2026-12-09 12:09 | Fase 1 | Creado Cargo Workspace en `Cargo.toml` con `core-db`, `core-net`, `core-export` y `app-ui`. |
| 2026-12-09 12:11 | Fase 2–4 | Implementados `core-db` (SQLite WAL + FTS5 + Zstd + keyring-rs), `core-net` (HTTP, GraphQL, WS, SSE, gRPC) y `core-export` (JSON/YAML, cURL, Postman, OpenAPI). |
| 2026-12-09 12:15 | Fase 5–6 | Implementado `app-ui` con GPUI nativo, `tray-icon`, `global-hotkey` (`Alt+Space`), respuesta en 2 niveles, historial paginado (20/pág), confirmación de borrado + Undo 10s y `.github/workflows/release.yml`. |
| 2026-12-09 12:22 | Verificación | `cargo test --workspace` pasó 10/10 pruebas (`core-db`: 4, `core-export`: 4, `core-net`: 2) y `cargo build --bin api-rust` compiló exitosamente el ejecutable nativo `target/debug/api-rust.exe`. |
| 2026-12-09 12:28 | Fix HTTP GET | Corregido bug donde las peticiones `GET`/`HEAD` enviaban un body JSON por defecto (`400 Bad Request` en proxies estrictos como Google Front End / Cloud Run). Agregado test `get_request_never_sends_body_or_content_length` (11/11 tests OK) y cadena completa de causas en errores de red. |
| 2026-12-09 14:13 | Rediseño UI/UX | Interfaz profesional minimalista: bordes afilados (`2px`), botones sin background (solo texto e íconos con colores semánticos), dropdowns de Protocolo y Método, badge sólido exclusivo para código HTTP (`200`, `405`, etc.), selección de texto con mouse (arrastre + doble clic + `Ctrl+A/C/X/V`) en el buscador, ícono de basura en filas de Params/Headers, borrado total en Historial con confirmación + Undo 10s, y **Modo Consultas Rápidas** compacto con redimensionado dinámico de ventana (`⊞`/`⊟` o `Ctrl+E`). |
| 2026-12-09 14:18 | Ícono Nativo | Integrado `Icon.webp` mediante `crates/app-ui/build.rs` (conversión a `.ico` 256×256 + recurso Win32 ID 1 con `embed-resource`), aplicado a la ventana y barra de tareas (`WM_SETICON` `ICON_SMALL`/`ICON_BIG`) y a la bandeja del sistema (`tray-icon`). Compilación verificada (`cargo build --bin api-rust`). |
| 2026-12-09 14:35 | Paridad Postman/Bruno | Agregados: múltiples pestañas (`Ctrl+T`), sidebar plegable de Colecciones (`☰`, `Ctrl+S`), **Collection Runner** (`▶▶`), Entornos `{{var}}` editables y persistidos en SQLite, Aserciones declarativas y Extractores JSONPath (`$.token -> var`), consola en vivo WebSocket/SSE, pegado inteligente de `cURL`, visor de respuesta con scroll, `Ctrl+F`, pretty/minify `{}` y copiar `⎘`, generador de **Code Snippets** (`cURL`, `fetch`, `Rust`, `Go`, `Python`), exportación/importación **Git-First YAML** (estilo Bruno), subida de archivos `@ruta` en `Form-Data`, y configuración de Proxy/SSL/Timeout (`⚙`). |
| 2026-12-09 14:38 | Docs Open Source | Creados `README.md`, `LICENSE` (MIT) y `.gitignore`. |
| 2026-12-09 14:48 | Polish & Release | Eliminados emojis de color por íconos monocromáticos azules, agregado cursor vertical parpadeante en todos los inputs, implementado "Todos" global en Historial (sin importar paginación), 14/14 tests OK y binario `target/release/api-rust.exe` compilado con éxito. |
