<p align="center"><img src="recursos/icono.svg" width="96" alt=""></p>
<h1 align="center">Filles</h1>
<p align="center">Explorador de archivos sencillo y rápido para Linux. Abre en una décima de segundo.</p>
<p align="center"><em>A simple, fast file manager for Linux, written in Rust with egui. The interface is in Spanish and English.</em></p>

![Una carpeta con imágenes](recursos/capturas/principal.png)

- **Rápido:** una carpeta con diez mil cosas se mueve igual que una con diez, y en reposo no gasta nada.
- **Vista rápida:** Espacio enseña en grande lo elegido sin abrir ningún programa: fotos, GIF, vídeos, música, la primera
  página de un PDF, textos y lo que hay dentro de una carpeta o un comprimido. Las flechas pasan a lo siguiente.
- **Se reconoce de un vistazo:** las fotos asoman de su carpeta, los vídeos dicen cuánto duran y los PDF parecen hojas.
  Al ordenar por fecha, la lista se separa en «Hoy», «Ayer», «Esta semana»…
- **Todo se deshace** con Ctrl+Z: copiar, mover, cambiar nombres, borrar y extraer.
- **Comprimidos:** un doble clic los saca al lado, también con contraseña. Al comprimir, el final del nombre dice el formato
  (`.zip`, `.7z`, `.tar.zst`…).
- **Discos:** los que no están montados salen apagados en la barra. Un clic los monta y entra; un botón los
  expulsa. Una barrita enseña lo llenos que están.
- **Se lleva bien con los demás:** arrastrar y pegar desde y hacia otros programas, la misma papelera, las mismas miniaturas
  y las mismas carpetas fijadas que Nautilus, y los iconos de tu tema.
- **Cabe en media pantalla:** con la ventana estrecha, la barra se queda en los iconos.
- Pestañas, lista o cuadrícula, orden por carpeta, búsqueda en subcarpetas, «Abrir con» y propiedades.

| Vista rápida | Lista |
| --- | --- |
| ![Una imagen en la vista rápida](recursos/capturas/vistazo.png) | ![La misma carpeta en lista](recursos/capturas/lista.png) |

## Tus archivos, a salvo

- Borrar es mandar a la papelera, la misma de los demás programas. Solo desde ella se borra de verdad, y pregunta antes.
- Nunca se pisa un archivo sin preguntar, y lo que se reemplaza va a la papelera.
- Lo que se está copiando tiene un nombre oculto (`.filles-….parte`) hasta que está entero: si se corta, no queda nada
  que parezca acabado.
- Al mover entre discos, el original se quita cuando la copia ya está escrita, y solo si no cambió mientras tanto.
- Un comprimido se saca entero o no se saca, siempre en un sitio nuevo.

Todavía no hace: carpetas de red, extensiones ni abrir como administrador.

## Instalar

Hace falta [Rust](https://rustup.rs). Está probado con Rust 1.97 en Arch Linux, con Hyprland y NVIDIA.

```sh
git clone https://github.com/bubblegaspi/filles
cd filles
recursos/instalar.sh                    # programa, icono y entrada en el menú, para tu usuario
recursos/instalar.sh --predeterminado   # además, abre las carpetas de los demás programas
recursos/instalar.sh --quitar
```

Lo demás es opcional, y sin ello solo falta esa parte:

| Para | Hace falta |
| --- | --- |
| comprimidos | `bsdtar` (libarchive), y `7zip` para los 7z y rar con contraseña |
| montar discos | `udisks2` |
| ver vídeos y oír música en la vista rápida | `mpv` (libmpv) |
| miniaturas de vídeo, cuánto dura y portadas | `ffmpeg` |
| ver los PDF | `poppler` |

En Arch: `sudo pacman -S --needed libarchive 7zip udisks2 mpv ffmpeg poppler`

## Usarlo

```sh
filles                            # tu carpeta personal
filles ~/Descargas ~/Documentos   # cada una en una pestaña
filles ~/Imágenes/foto.jpg        # su carpeta, con esa elegida
```

| Tecla | Ratón | Qué hace |
| --- | --- | --- |
| Intro | doble clic | abrir |
| Espacio | clic derecho | vista rápida; Espacio o Esc la cierran |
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
| | clic derecho en una carpeta o en la barra | fijarla en la barra, quitarla |
| Ctrl+Mayús+C | clic derecho | copiar la ruta |
| Ctrl+H, F9, F5 | ☰ | ocultos, barra lateral, actualizar |
| | ☰ | dejar Filles en segundo plano |

El orden se recuerda para cada carpeta; la vista y los tamaños, para todas.

Casi todo lo que tarda en abrir es encender la tarjeta gráfica. Con «Dejar en segundo plano», un Filles ya encendido espera a
que haga falta: la ventana sale en unos 20 ms en vez de 110, a cambio de unos 20 MB de memoria. Solo en Wayland. Empieza al
abrir la primera ventana; para tenerlo desde el principio, que el escritorio ejecute `filles --espera` al arrancar.

## Por dentro

- `leer.rs`: lo que hay en una carpeta, su orden («foto 9» antes que «foto 10») y las búsquedas. Siempre en otro hilo.
- `pestana.rs`: qué se ve en cada pestaña, lo elegido y por dónde se ha pasado. `mirar.rs`: avisa de los cambios (inotify).
- `dibujos.rs`: cuatro hilos que hacen los iconos y las miniaturas de lo que se ve, y nada más.
- `miniaturas.rs`: las guarda en `~/.cache/thumbnails`, las mismas que usan Nautilus y los demás.
- `marcas.rs`: lo que se dibuja sobre cada miniatura según lo que es. `asomar.rs`: las carpetas con sus fotos.
- `temas.rs`: los iconos del tema del escritorio. `tipos.rs`: qué es cada archivo, según shared-mime-info.
- `tareas.rs`: copiar, mover y borrar, cada cosa en su hilo, apuntando cómo se deshace. `papelera.rs`: la de freedesktop.
- `ordenes.rs`: qué se hace con lo elegido, lo pegado y lo soltado. `cuadros.rs`: las preguntas, los avisos y el avance.
- `discos.rs`: qué discos hay, según udev, y montarlos con udisks. `comprimidos.rs`: cómo se llama a `bsdtar`.
- `programas.rs`: los programas instalados y cuál abre cada tipo. `fichas.rs`: los cuadros de «Abrir con» y propiedades.
- `vistazo.rs`: la vista rápida. Dos hilos leen lo que se ve y las fotos de los lados. `vista.rs`: el zoom. `video.rs`: vídeo
  y sonido con libmpv.
- `servicio.rs`: contesta por D-Bus al «mostrar en la carpeta» de los navegadores. Lo arranca el sistema y se va solo.
- `animar.rs`: los cambios de color, lo que se desliza y lo que aparece y se va.
- `fondo.rs`: el que espera en segundo plano para abrir al instante.
- `arrastre.rs`: arrastrar y el portapapeles en Wayland, que la librería de ventanas no sabe.
- `lugares.rs`: la barra lateral. Las carpetas fijadas son las de `~/.config/gtk-3.0/bookmarks`, las de Nautilus.
- `app.rs`: la ventana, el teclado y los archivos. `mandos.rs`: lo de alrededor. `cristal.rs`: el desenfoque.
- `tema.rs`: usa los colores de `~/.cache/osd-theme/colors.json` si existe.

Los textos salen en español o en inglés según el idioma del sistema. Comparte `cristal.rs`, `idioma.rs`, `imagen.rs`,
`tema.rs`, `video.rs` y `vista.rs` con
[Peekles](https://github.com/bubblegaspi/peekles).

    cargo test --release

Para probar la ventana en un Hyprland anidado sirve el ratón virtual de Peekles (`pruebas/raton`).

## Licencia

[MIT](LICENSE). La letra es [Inter](https://rsms.me/inter/), con licencia [SIL OFL](assets/Inter-OFL.txt).
