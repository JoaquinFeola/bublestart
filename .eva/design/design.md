# Diseño

- **Cubre**: la ventana de la app, `ui/app.slint`.
- **Idea**: que elegir apps dé gusto y sea rápido. La decisión fuerte es el panel amarillo entero con un número gigante: cuántas elegiste y, al instalar, el porcentaje total.
- **Valores**: colores y tamaños en `global Tema` de `ui/app.slint`. Tinta casi negra sobre amarillo y sobre crema; azul solo para el foco; rojo solo para fallas. Los colores de categoría están en `src/catalogo.txt` y solo aparecen en los bloques de progreso. Tipografía Bricolage Grotesque en 400, 600 y 800.
- **Piezas**: `Boton` (principal o con borde), `Casilla`, `Entrada` del índice, `Nota` (aviso arriba del catálogo, con su botón al lado), franja oscura con un tramo redondeado por app, `Barra` (tramo y fila en curso). Una app instalada lleva tilde fijo en gris arena y **Desinstalar** como botón liviano; la confirmación va en la misma fila. En **Instaladas** la fila es más ancha (una columna menos): dice qué versión salió y suma **Actualizar**, liviano pero en tinta y seminegrita.
- **Respaldo**: página propia con las mismas `Casilla`. La franja crema de abajo, con `Barra` arriba, acompaña en toda la app mientras hay una copia en marcha, en pausa o recién terminada.
- **Movimiento**: solo en `Barra`, que avanza de forma continua y tiene un brillo que la recorre. Nada de tramos que saltan. Lo demás cambia en el lugar.
- **Logo**: "Despegue", un personaje amarillo que sale volando con un globo de chicle rosa. Original en `ui/bublestart.svg`; de ahí salen `ui/bublestart.ico` y `ui/bublestart.png`. Hasta 32 px va recortado y sin la sombra del piso. Es lo único con degradados y sombras: ese estilo no pasa a la ventana.
- **Lo que no va en la ventana**: tarjetas, iconos de apps, sombras, degradados (salvo el brillo de `Barra`), aspecto anticuado. Una falla se ve por el texto y por el bloque a media altura, no solo por el color.
