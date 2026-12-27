# Diseño

- **Cubre**: la ventana de la app, `ui/app.slint`.
- **Idea**: que elegir apps dé gusto y sea rápido. La decisión fuerte es el panel amarillo entero con un número gigante: cuántas elegiste y, al instalar, cuántas van.
- **Valores**: colores y tamaños en `global Tema` de `ui/app.slint`. Tinta casi negra sobre amarillo y sobre crema; azul solo para el foco; rojo solo para fallas. Los colores de categoría están en `src/catalogo.txt` y solo aparecen en los bloques de progreso. Tipografía Bricolage Grotesque en 400, 600 y 800.
- **Piezas**: `Boton` (principal o con borde), `Casilla`, `Entrada` del índice, `Nota` (aviso arriba del catálogo, con su botón al lado), franja oscura de bloques (uno por app).
- **Movimiento**: ninguno; el número y los bloques cambian en el lugar.
- **Logo**: "Despegue", un personaje amarillo que sale volando con un globo de chicle rosa. Original en `ui/bublestart.svg`; de ahí salen `ui/bublestart.ico` y `ui/bublestart.png`. Hasta 32 px va recortado y sin la sombra del piso. Es lo único con degradados y sombras: ese estilo no pasa a la ventana.
- **Lo que no va en la ventana**: tarjetas, iconos de apps, sombras, degradados. Una falla se ve por el texto y por el bloque a media altura, no solo por el color.
