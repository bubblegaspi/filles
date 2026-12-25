# Filles

Un explorador de archivos sencillo y rápido para Linux, en Rust y egui. Abre en una décima de segundo, y una carpeta con
diez mil cosas se mueve igual que una con diez.

    filles                      # tu carpeta personal
    filles ~/Descargas ~/Fondos # cada una en una pestaña
    filles ~/Fondos/ai.jpg      # su carpeta, con ese elegido

De momento mira, busca y abre: **no cambia ningún archivo**. Lo que viene: copiar, mover, renombrar y la papelera, con
deshacer; después discos, comprimidos y «Abrir con»; y al final la vista rápida con Espacio.

| Tecla | Ratón | Qué hace |
| --- | --- | --- |
| Intro | doble clic | abrir |
| Ctrl+Intro | clic del medio en una carpeta | abrirla en otra pestaña |
| escribir, Ctrl+F | lupa | buscar aquí y en las subcarpetas |
| Ctrl+L | clic en la ruta | escribir una ruta; el tabulador la completa |
| Alt+← →, Alt+↑, Retroceso | botones laterales | atrás, adelante, subir |
| Ctrl+T, Ctrl+W, Ctrl+Tab, Alt+1…9 | + | pestañas |
| Ctrl+1, Ctrl+2 | botón de la vista | lista, cuadrícula |
| Ctrl++, Ctrl+− | Ctrl+rueda | tamaño de los iconos |
| flechas, Mayús, Ctrl+A | Ctrl o Mayús+clic, arrastrar un recuadro | elegir |
| | arrastrar un archivo | llevar una copia a otro programa |
| Ctrl+Mayús+C | clic derecho | copiar la ruta |
| Ctrl+H, F9, F5 | ☰ | ocultos, barra lateral, actualizar |

El orden se recuerda para cada carpeta; la vista y los tamaños, para todas.

## Instalar

Hace falta [Rust](https://rustup.rs). Para las miniaturas de vídeo y las portadas, `ffmpeg`; para las de PDF, `poppler`.

    recursos/instalar.sh             # programa, icono y entrada en el menú, para tu usuario
    recursos/instalar.sh --quitar

## Por dentro

- `leer.rs`: lo que hay en una carpeta, su orden («foto 9» antes que «foto 10») y las búsquedas. Siempre en otro hilo.
- `pestana.rs`: qué se ve en cada pestaña, lo elegido y por dónde se ha pasado. `mirar.rs`: avisa de los cambios (inotify).
- `dibujos.rs`: cuatro hilos que hacen los iconos y las miniaturas de lo que se ve, y nada más.
- `miniaturas.rs`: las guarda en `~/.cache/thumbnails`, las mismas que usan Nautilus y los demás.
- `temas.rs`: los iconos del tema del escritorio. `tipos.rs`: qué es cada archivo, según shared-mime-info.
- `arrastre.rs`: llevar archivos a otro programa en Wayland, que la librería de ventanas no sabe.
- `lugares.rs`: la barra lateral. Las carpetas fijadas son las de `~/.config/gtk-3.0/bookmarks`, las de Nautilus.
- `app.rs`: la ventana, el teclado y los archivos. `mandos.rs`: lo de alrededor. `cristal.rs`: el desenfoque.
- `tema.rs`: usa los colores de `~/.cache/osd-theme/colors.json` si existe.

Los textos salen en español o en inglés según el idioma del sistema. Comparte `cristal.rs`, `idioma.rs`, `imagen.rs` y
`tema.rs` con Peekles.

    cargo test --release

Para probar la ventana en un Hyprland anidado sirve el ratón virtual de Peekles (`pruebas/raton`).
