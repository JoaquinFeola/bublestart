# Instalador

## Para quién y por qué
Alguien que acaba de formatear Windows y quiere sus apps de siempre sin buscar cada instalador.

## Hecho significa
- Al abrir se ven las categorías, el número de elegidas y casilleros; las ya instaladas lo dicen.
- Buscar filtra en todas las categorías; sin resultados ofrece limpiar la búsqueda.
- "Elegir las que tengo" marca lo instalado y "Guardar lista" crea `bublestart-lista.txt` junto al .exe; al abrir, si está, se marca sola.
- Instalar va de a una app, muestra el estado de cada una y dice por qué falló la que falle. Se puede parar entre apps y reintentar.
- Sin winget, lo explica y abre la Store.
- En reposo: 0 % de CPU. Los instaladores corren con prioridad baja y tope de 50 % de CPU.

## Fuera de alcance
Desinstalar, actualizar en segundo plano, guardar configuraciones de cada app, macOS y Linux.

## Contratos
- `src/catalogo.txt`: `Nombre | origen | registro`. Origen: ID de winget, `tienda:ID`, `web:URL`.
- `bublestart-lista.txt`: un origen por línea, `#` comenta. Solo se aceptan IDs con letras, números y `. + _ -`.
- winget se llama por ruta absoluta, sin shell, con `--exact` y origen fijo. Nunca se omite la verificación de hash.

## Archivos
`src/{main,catalogo,winget,instaladas,sistema,cola}.rs`, `src/catalogo.txt`, `ui/app.slint`, `build.rs`.
