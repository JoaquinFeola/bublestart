# Respaldo

## Para quién y por qué
Quien va a formatear y no quiere perder sus carpetas: las copia a otro disco desde bublestart y las trae de vuelta después.

## Hecho significa
- La entrada **Respaldo** muestra las carpetas personales con su tamaño, deja agregar otras y elegir en qué disco guardarlas. El disco de Windows no se ofrece: se borra al formatear.
- Copia todo a `X:\Respaldo de bublestart`, relee cada copia desde el disco y compara su huella SHA-256 con la del original.
- Nunca borra ni modifica un original. Al restaurar nunca pisa un archivo distinto: deja el del respaldo al lado, con "(respaldo)" en el nombre.
- Una franja muestra en toda la app qué hace y cuánto falta. Se puede pausar. La ventana responde siempre.
- Si se corta (app cerrada, PC apagada, disco desconectado), al abrir ofrece seguir. Lo ya copiado no se repite y un archivo grande sigue por donde iba.
- Instalar durante una copia deja las apps en la fila y arrancan solas al terminar. La fila también queda anotada: si se corta, al abrir las apps siguen elegidas.
- Lo que no se pudo copiar queda en una lista con su motivo.

## Fuera de alcance
Comprimir, mover (borrar el original), discos de red, configuraciones de programas, copias programadas.

## Contratos
- Copia otro proceso de la misma app (`--respaldar`), con prioridad baja. Termina si se cierra la ventana.
- `X:\Respaldo de bublestart\registro.txt`: una línea por archivo, `C|V`, huella, tamaño, fecha y ruta, con tabulaciones. `C` copiado, `V` comprobado; vale la última. Una línea cortada se ignora.
- `%LOCALAPPDATA%\bublestart\`: `encargo.txt` (lo que está a medias), `avance.txt`, `fallas.txt`, `restaurado.txt`, `cola.txt`.
- El respaldo incluye `bublestart.exe` y `bublestart-lista.txt`.

## Archivos
`src/copia.rs` (copiar, comprobar, retomar), `src/respaldo.rs` (procesos, discos, carpetas), `src/main.rs`, `ui/app.slint`.
