# Filles

Un explorador de archivos sencillo y rápido para Linux, en Rust y egui. Abre en una décima de segundo, y una carpeta con
diez mil cosas se mueve igual que una con diez.

    filles                      # tu carpeta personal
    filles ~/Descargas ~/Fondos # cada una en una pestaña
    filles ~/Fondos/ai.jpg      # su carpeta, con ese elegido

Copia, mueve, cambia nombres y borra, y todo se deshace con Ctrl+Z. Sus reglas:

- Borrar es mandar a la papelera, la misma de los demás programas. Solo desde ella se borra de verdad, y pregunta antes.
- Nunca se pisa un archivo sin preguntar, y lo que se reemplaza va a la papelera.
- Lo que se está copiando tiene un nombre oculto (`.filles-….parte`) hasta que está entero: si se corta, no queda nada
  que parezca acabado.
- Al mover entre discos, el original se quita cuando la copia ya está escrita, y solo si no cambió mientras tanto.
- Un comprimido se saca entero o no se saca, siempre en un sitio nuevo.

Los discos sin montar salen apagados en la barra: un clic los monta y entra, y el botón de expulsar los quita. Un doble
clic en un comprimido lo saca al lado; al comprimir, el final del nombre dice el formato (`.zip`, `.7z`, `.tar.zst`…).

Espacio enseña en grande lo elegido sin abrir ningún programa: fotos, GIF, vídeos, música, la primera página de un PDF,
textos y lo que hay dentro de una carpeta o un comprimido. Con ella abierta, las flechas pasan a lo siguiente.

| Tecla | Ratón | Qué hace |
| --- | --- | --- |
| Intro | doble clic | abrir |
| Espacio | | vista rápida; Espacio o Esc la cierran |
| | rueda, arrastrar, doble clic | en una foto de la vista rápida: acercar, mover, tamaño real |
| M | clic en el vídeo | en la vista rápida: sin sonido; pausar |
| Ctrl+Intro | clic del medio en una carpeta | abrirla en otra pestaña |
| escribir, Ctrl+F | lupa | buscar aquí y en las subcarpetas |
| Ctrl+L | clic en la ruta | escribir una ruta; el tabulador la completa |
| Alt+← →, Alt+↑, Retroceso | botones laterales | atrás, adelante, subir |
| Ctrl+T, Ctrl+W, Ctrl+Tab, Alt+1…9 | + | pestañas |
| Ctrl+1, Ctrl+2 | botón de la vista | lista, cuadrícula |
| Ctrl++, Ctrl+− | Ctrl+rueda | tamaño de los iconos |
| flechas, Mayús, Ctrl+A | Ctrl o Mayús+clic, arrastrar un recuadro | elegir |
| Ctrl+C, Ctrl+X, Ctrl+V | clic derecho | copiar, cortar y pegar, también con otros programas |
| Supr | arrastrar a la papelera | mandar a la papelera |
| F2 | clic derecho | cambiar el nombre |
| Ctrl+Mayús+N | clic derecho en el fondo | carpeta nueva |
| Ctrl+Z, Ctrl+Mayús+Z | «Deshacer» en el aviso | deshacer, rehacer |
| | arrastrar a una carpeta, a la barra, a la ruta o a una pestaña | mover; a otro disco, copiar |
| | con Ctrl, con Mayús | copiar siempre, mover siempre |
| | arrastrar a otro programa | llevar una copia |
| | arrastrar desde otro programa | traer archivos, o una imagen de una página |
| Alt+Intro | clic derecho | propiedades |
| | clic derecho | abrir con otro programa, comprimir, extraer |
| Ctrl+Mayús+C | clic derecho | copiar la ruta |
| Ctrl+H, F9, F5 | ☰ | ocultos, barra lateral, actualizar |

El orden se recuerda para cada carpeta; la vista y los tamaños, para todas.

## Instalar

Hace falta [Rust](https://rustup.rs). Para los comprimidos, `bsdtar` (libarchive), y `7zip` si son 7z o rar con
contraseña; para montar discos, `udisks2`. Para ver vídeos y oír música en la vista rápida,
`mpv` (libmpv). Para las miniaturas de vídeo y las portadas, `ffmpeg`; para las de PDF, `poppler`.

    recursos/instalar.sh             # programa, icono y entrada en el menú, para tu usuario
    recursos/instalar.sh --predeterminado   # además, abre las carpetas de los demás programas
    recursos/instalar.sh --quitar

## Por dentro

- `leer.rs`: lo que hay en una carpeta, su orden («foto 9» antes que «foto 10») y las búsquedas. Siempre en otro hilo.
- `pestana.rs`: qué se ve en cada pestaña, lo elegido y por dónde se ha pasado. `mirar.rs`: avisa de los cambios (inotify).
- `dibujos.rs`: cuatro hilos que hacen los iconos y las miniaturas de lo que se ve, y nada más.
- `miniaturas.rs`: las guarda en `~/.cache/thumbnails`, las mismas que usan Nautilus y los demás.
- `temas.rs`: los iconos del tema del escritorio. `tipos.rs`: qué es cada archivo, según shared-mime-info.
- `tareas.rs`: copiar, mover y borrar, cada cosa en su hilo, apuntando cómo se deshace. `papelera.rs`: la de freedesktop.
- `ordenes.rs`: qué se hace con lo elegido, lo pegado y lo soltado. `cuadros.rs`: las preguntas, los avisos y el avance.
- `discos.rs`: qué discos hay, según udev, y montarlos con udisks. `comprimidos.rs`: cómo se llama a `bsdtar`.
- `programas.rs`: los programas instalados y cuál abre cada tipo. `fichas.rs`: los cuadros de «Abrir con» y propiedades.
- `vistazo.rs`: la vista rápida. Dos hilos leen lo que se ve y las fotos de los lados. `vista.rs`: el zoom. `video.rs`: vídeo
  y sonido con libmpv.
- `servicio.rs`: contesta por D-Bus al «mostrar en la carpeta» de los navegadores. Lo arranca el sistema y se va solo.
- `animar.rs`: los cambios de color y lo que aparece y se va.
- `arrastre.rs`: arrastrar y el portapapeles en Wayland, que la librería de ventanas no sabe.
- `lugares.rs`: la barra lateral. Las carpetas fijadas son las de `~/.config/gtk-3.0/bookmarks`, las de Nautilus.
- `app.rs`: la ventana, el teclado y los archivos. `mandos.rs`: lo de alrededor. `cristal.rs`: el desenfoque.
- `tema.rs`: usa los colores de `~/.cache/osd-theme/colors.json` si existe.

Los textos salen en español o en inglés según el idioma del sistema. Comparte `cristal.rs`, `idioma.rs`, `imagen.rs`,
`tema.rs`, `video.rs` y `vista.rs` con Peekles.

    cargo test --release

Para probar la ventana en un Hyprland anidado sirve el ratón virtual de Peekles (`pruebas/raton`).
