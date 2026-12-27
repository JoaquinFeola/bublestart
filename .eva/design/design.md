# Diseño

- **Cubre**: la ventana de la app, `ui/app.slint`.
- **Idea**: que elegir apps dé gusto y sea rápido. La decisión fuerte es el panel amarillo entero con un número gigante: cuántas elegiste y, al instalar, cuántas van.
- **Valores**: colores y tamaños en `global Tema` de `ui/app.slint`. Tinta casi negra sobre amarillo y sobre crema; azul solo para el foco; rojo solo para fallas. Los colores de categoría están en `src/catalogo.txt` y solo aparecen en los bloques de progreso. Tipografía Bricolage Grotesque en 400, 600 y 800.
- **Piezas**: `Boton` (principal o con borde), `Casilla`, `Entrada` del índice, franja oscura de bloques (uno por app).
- **Movimiento**: ninguno; el número y los bloques cambian en el lugar.
- **Lo que no va**: tarjetas, iconos de apps, sombras, degradados. Una falla se ve por el texto y por el bloque a media altura, no solo por el color.
