<img src="ui/bublestart.svg" alt="Logo de bublestart: un personaje amarillo que sale volando con un globo de chicle rosa" width="140">

# bublestart

App de escritorio para quien acaba de formatear Windows: marcás tus apps en un catálogo por categorías y las instala en su última versión, de a una. Está hecha en Rust, es un solo `.exe` y no necesita ningún otro programa además de winget.

![Catálogo de bublestart](.eva/design/v2/catalogo.png)

![Una instalación en curso](.eva/design/v2/instalacion.png)

## Descargar

En [Releases](https://github.com/JoaquinFeola/bublestart/releases/latest) hay dos versiones:

- `bublestart-…-portable.exe`: se abre sin instalar. Es la que conviene llevar en un pendrive.
- `bublestart-…-instalador.exe`: la agrega al menú Inicio, sin pedir permiso de administrador.

## Usarla

1. **Antes de formatear**, abrí bublestart y tocá **Guardar lista**. Anota las apps que ya tenés instaladas y las que hayas marcado, y queda en la misma carpeta que la app: copiá `bublestart-lista.txt` y la versión portable a un pendrive.
2. **Después de formatear**, abrí la versión portable con la lista en la misma carpeta: tus apps aparecen marcadas. Agregá o sacá las que quieras y tocá **Instalar**.

Sin lista también sirve: entrá a cada categoría o usá el buscador.

Si marcás más de una app, Windows pide permiso de administrador una sola vez, al empezar, y vale para toda la tanda. Si decís que no, igual sigue: Windows va a preguntar por cada app que lo necesite. En una cuenta sin permisos de administrador también pregunta por cada una.

Mientras instala se ve el porcentaje total y qué está haciendo cada app. Lo descargado es un dato real; el tramo final, cuando corre el instalador, se estima por tiempo porque los instaladores no dicen cuánto les falta.

NVIDIA App y PSeInt no están en winget: para esas se abre su página oficial. **Parar** espera a que termine la app en curso.

### Respaldo de tus carpetas

En **Respaldo** copiás tus carpetas a un pendrive u otro disco antes de formatear:

1. Marcá qué copiar (Escritorio, Documentos, Imágenes, Videos, Música, Descargas o las que agregues) y en qué disco. El de Windows no aparece, porque se borra al formatear. Fijate que el disco elegido no sea otra partición que también vayas a borrar.
2. Tocá **Respaldar**. Queda todo en `Respaldo de bublestart`, junto con la app y tu lista.
3. En el Windows nuevo, abrí `bublestart.exe` desde esa carpeta, entrá a **Respaldo** y tocá **Traer de vuelta**. Tus carpetas vuelven a su lugar y las que agregaste van a `Recuperado`, en tu carpeta de usuario.

Los originales nunca se tocan. Cada copia se relee del disco y se compara con el original, así que el proceso tarda más que una copia común. Al traer de vuelta no se pisa nada: si ya hay un archivo distinto con ese nombre, el del respaldo queda al lado con «(respaldo)».

Podés seguir usando la app mientras copia: abajo se ve cuánto falta. Si tocás **Instalar**, las apps quedan en la fila y empiezan solas al terminar. Si cerrás la app, se apaga la PC o se desconecta el disco, la próxima vez ofrece **Seguir** desde donde estaba. No copia lo que esté abierto en otra app ni lo que OneDrive tenga solo en la nube: al terminar te muestra cuáles fueron. Tampoco guarda programas ni sus configuraciones.

### Apps instaladas

Las que ya están en la PC aparecen con un tilde fijo, en su categoría y juntas en **Instaladas**. **Desinstalar** pide confirmación en la misma fila y corre el desinstalador de la app. Las que están instaladas para toda la PC, como Chrome, necesitan el permiso de administrador y Windows lo pide en ese momento. Si winget no puede con alguna, se abre la configuración de Windows.

En **Instaladas**, las que tienen una versión nueva van primero y dicen cuál salió. **Actualizar** pone al día esa app y, si hay más de una, el botón de arriba las actualiza todas con un solo permiso. Conviene cerrarlas antes. Nada se actualiza sin que lo pidas. Las apps de la Microsoft Store no aparecen con ese botón: las actualiza la Store.

### Actualizar bublestart

Al abrir, la app busca en GitHub si hay una versión nueva. Si la hay, lo avisa arriba del catálogo: **Actualizar y reiniciar** la descarga, la verifica, reemplaza el `.exe` y vuelve a abrir con las mismas apps marcadas. **Ahora no** esconde el aviso hasta la próxima vez. Nunca se actualiza sola.

Funciona a partir de la versión 0.3.0; las anteriores hay que cambiarlas a mano una vez. Si la instalaste, la lista de aplicaciones de Windows sigue mostrando la versión con la que la instalaste.

## Requisitos

Windows 10 u 11 de 64 bits, internet y winget, que viene con Windows 11. Si falta, la app lo avisa y abre la Store para conseguirlo.

## Seguridad

- Descarga con winget desde el repositorio de Microsoft o la Microsoft Store. winget compara cada instalador con su huella publicada y, si no coincide, no lo ejecuta. bublestart nunca saltea esa verificación.
- Llama a winget por su ruta fija y con el ID exacto de cada app. De una lista solo acepta IDs válidos; las direcciones web que no estén en el catálogo se ignoran.
- La ventana corre sin permiso de administrador. Al instalar varias apps, o al desinstalar una que lo necesita, el permiso lo recibe otra copia de bublestart, sin ventana, que solo acepta IDs válidos para instalar o desinstalar con winget y se cierra al terminar. Las apps que se abren solas al instalarse pueden quedar abiertas como administrador hasta que las cierres.
- Para actualizarse descarga solo por HTTPS desde las releases de este repositorio y compara el archivo con `SHA256SUMS.txt`; si no coincide, no lo usa. Usa el `curl.exe` de Windows. Aparte de eso y de lo que hace winget, solo le pregunta al servidor de cada app cuánto pesa la descarga. No envía datos tuyos.
- El `.exe` no está firmado, así que SmartScreen puede advertir al abrirlo. Cada release incluye `SHA256SUMS.txt` y un comprobante de que se compiló en GitHub a partir de este código: `gh attestation verify archivo.exe --repo JoaquinFeola/bublestart`.

## Consumo

El respaldo lo hace otra copia de bublestart, sin ventana y con prioridad baja, que se cierra al terminar o al cerrar la app.

Instala una app por vez. winget y lo que él abre corren con prioridad baja y usan como mucho la mitad del procesador. Si no diste el permiso al empezar, los instaladores que lo piden los maneja Windows y pueden quedar fuera de ese límite.

## Desarrollo

Hace falta [Rust](https://rustup.rs) 1.95 o posterior y las herramientas de C++ de Visual Studio.

```powershell
cargo run
cargo test
cargo build --release
```

El ejecutable queda en `target\release\bublestart.exe`. El que se publica pesa un poco menos, porque GitHub lo optimiza más.

La carpeta `target` es la caché de compilación: ocupa unos 3 GB, crece con el tiempo y no se sube a GitHub. Se vacía con `cargo clean`, y la compilación siguiente tarda un par de minutos.

Para agregar una app, sumá una línea en `src/catalogo.txt` con su nombre y su ID, que se busca con `winget search nombre`. Lo que responde winget en cada instalación queda en `%TEMP%\bublestart`; lo que está a medias, en `%LOCALAPPDATA%\bublestart`.

### Publicar una versión

Se hace sola al subir a `main`. El comienzo del mensaje de cada commit decide qué pasa:

| Commit | Efecto |
| --- | --- |
| `feat: ...` | Sube la versión del medio (0.1.0 → 0.2.0) y publica |
| `fix: ...` o `perf: ...` | Sube la última (0.1.0 → 0.1.1) y publica |
| `docs:`, `chore:`, `test:`, `refactor:` | No publica |

GitHub corre los tests, compila, escribe `CHANGELOG.md` y publica los instaladores. Después conviene hacer `git pull`, porque agrega un commit con la versión nueva.

## Licencias

La interfaz usa [Slint](https://slint.dev) bajo su licencia libre de regalías, que pide mostrar esta insignia donde se descargue la app: [![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev). La tipografía es Bricolage Grotesque, bajo [OFL](ui/fonts/OFL.txt).
