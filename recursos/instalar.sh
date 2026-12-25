#!/bin/sh
# Instala el programa para tu usuario, con su icono y su entrada en el menu de aplicaciones.
# Uso: recursos/instalar.sh [--predeterminado | --quitar]
#   --predeterminado  ademas, las carpetas y el «mostrar en la carpeta» de otros programas se abren con Filles
set -eu
id=filles
base=$(cd "$(dirname "$0")" && pwd)
datos=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin
servicio=$datos/dbus-1/services/org.freedesktop.FileManager1.service
releer() { busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig >/dev/null 2>&1 || true; }
if [ "${1:-}" = --quitar ]; then
    rm -f "$bin/$id" "$datos/applications/$id.desktop" "$datos/icons/hicolor/scalable/apps/$id.svg"
    if grep -qs "$bin/$id" "$servicio"; then rm -f "$servicio"; releer; fi
    echo "Quitado."
    exit
fi
# En la descarga ya compilada el programa esta al lado; en el codigo, en target/.
prog=$base/../$id
[ -f "$prog" ] || { (cd "$base/.." && cargo build --release); prog=$base/../target/release/$id; }
install -Dm755 "$prog" "$bin/$id"
install -Dm644 "$base/icono.svg" "$datos/icons/hicolor/scalable/apps/$id.svg"
mkdir -p "$datos/applications"
sed "s|^Exec=$id|Exec=$bin/$id|" "$base/$id.desktop" > "$datos/applications/$id.desktop"
update-desktop-database "$datos/applications" 2>/dev/null || true
echo "Instalado en $bin/$id"
if [ "${1:-}" = --predeterminado ]; then
    gio mime inode/directory $id.desktop >/dev/null
    mkdir -p "$datos/dbus-1/services"
    printf '[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=%s --servicio\n' "$bin/$id" > "$servicio"
    releer
    echo "Las carpetas se abren con Filles. Para volver a Nautilus: gio mime inode/directory org.gnome.Nautilus.desktop, y borrar $servicio"
fi
