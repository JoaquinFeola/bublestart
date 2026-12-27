# bublestart

App de escritorio para Windows en Rust + Slint (dibujado por software). Instala apps con winget.

- `cargo test`, `cargo run`, `cargo build --release`.
- `src/catalogo.txt`: las apps. `catalogo.rs`: lo lee, y también la lista del usuario.
- `src/winget.rs`: argumentos, códigos de salida y fases. `cola.rs`: orden de instalación.
- `src/sistema.rs`: límites de CPU y prioridad. `instaladas.rs`: registro de Windows.
- `src/actualizacion.rs`: versión nueva de bublestart (buscar, verificar, reemplazar el .exe). Depende de los nombres `bublestart-x.y.z-portable.exe` y `SHA256SUMS.txt` de la release: no cambiarlos.
- `src/ayudante.rs`: el permiso único. Otra copia del .exe corre como administrador y recibe `instalar ID` o `desinstalar ID` por una tubería; la ventana nunca corre elevada.
- `src/avance.rs`: porcentaje de la app en curso, por el tamaño de lo que baja winget.
- `src/copia.rs`: copiar, comprobar por huella y retomar. `respaldo.rs`: discos, carpetas y el proceso que copia. Contratos en `.eva/specs/respaldo.md`.
- `src/main.rs`: une todo con `ui/app.slint`.

Reglas:
- Código, comentarios y textos en español rioplatense.
- La ventana no usa hilos ni toca otros discos (uno dormido la traba): eso va en procesos aparte. Un temporizador revisa los procesos y se apaga en reposo.
- Nunca pasar a winget opciones que salteen el hash, ni armar comandos con una shell.
- Antes de tocar la interfaz, leer `.eva/design/design.md`.
- Commits `feat:`, `fix:` o `perf:` en `main` publican una versión sola (`.github/workflows/release.yml`). El texto va al changelog: escribirlo para quien usa la app, en español.
- No tocar a mano la versión de `Cargo.toml` ni `CHANGELOG.md`.
- El .exe no puede depender de `vcruntime140.dll` (ver `.cargo/config.toml`).
