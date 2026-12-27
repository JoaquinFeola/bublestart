# Decisions

- 2026-12-27 · Started bublestart: stack rust, scale small · user · App de escritorio en Rust para quien acaba de formatear su PC con Windows y no tiene nada instalado: muestra un catálogo d…
- 2026-12-27 · App de escritorio en vez de terminal · user · Quiere que se vea bien
- 2026-12-27 · Instalar con winget, de a una app por vez y con prioridad baja · Claude · Verifica el hash de cada instalador y no satura la PC
- 2026-12-27 · Catálogo para el autor y otras personas · user · Se va a compartir el .exe
- 2026-12-27 · Interfaz con Slint y dibujado por software · Claude · Poca RAM y no depende de drivers de video. Licencia libre de regalías: pide mostrar la insignia "Made with Slint" donde se descargue
- 2026-12-27 · Diseño: amarillo con casilleros + índice de categorías + bloques de progreso · user · Mezcla de las tres propuestas
- 2026-12-27 · Repositorio público, con release automática en cada feat/fix a main (git-cliff + Inno Setup) · user · Compartir la app sin pasos a mano
- 2026-12-27 · Logo: Despegue (8), el personaje amarillo con el globo de chicle · user · Probó versiones menos tiernas y prefirió la original
- 2026-12-27 · Aviso de versión nueva al abrir, con descarga dentro de la app; nunca se actualiza sola · user · No tener que ir a GitHub a buscarla
- 2026-12-27 · Descarga con curl.exe de Windows y huella con BCrypt; un solo camino (reemplazar el .exe) para portable e instalada · Claude · Sin dependencias ni hilos nuevos
- 2026-12-27 · Sin información de depuración de bibliotecas y LTO "thin" en local, "fat" solo al publicar · Claude · target/debug pasó de 7,7 a 1,7 GB y recompilar la versión final de unos 80 a 29 s
- 2026-12-27 · Un solo permiso de administrador por tanda · user · Instalar en masa con un permiso por app es molesto
- 2026-12-27 · El permiso lo recibe un ayudante sin ventana, no la app entera · Claude · Menos superficie con privilegios, y las apps que rechazan administrador (Spotify) se instalan igual
- 2026-12-27 · Las instaladas van con tilde fijo y Desinstalar; ya no se pueden marcar para actualizar · user · Se ve qué hay en la PC
- 2026-12-27 · Guardar lista incluye las instaladas; se quitó "Elegir las que ya tengo" · Claude · Con el tilde fijo ya no tenía sentido
- 2026-12-27 · Barra continua con porcentaje; el tramo de instalación se estima por tiempo · user / Claude · No quiere un diseño anticuado, y los instaladores no informan su avance
- 2026-12-27 · Actualizar por app y todas juntas, en Instaladas; las de la Store quedan afuera · user / Claude · Con el tilde fijo no se podían actualizar, y la Store ya actualiza las suyas
- 2026-12-27 · El ayudante con permiso también desinstala, solo cuando el intento común falla por falta de permiso · Claude · Los .msi de toda la PC, como Chrome, no piden permiso solos
