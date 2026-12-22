// SPDX-License-Identifier: MIT
//! Interface text. English is the key; Spanish comes from the sorted table below.

/// Spanish texts by their English key, sorted by key (a test checks it).
const SPANISH: &[(&str, &str)] = &[
    ("2D", "2D"),
    ("3D", "3D"),
    ("About {}", "Acerca de {}"),
    ("Active", "Activa"),
    ("Add action", "Añadir acción"),
    ("Add node", "Añadir nodo"),
    ("Add property", "Añadir propiedad"),
    ("Align", "Alineación"),
    ("Ambient light", "Luz ambiente"),
    ("Appearance", "Aspecto"),
    ("Area", "Área"),
    ("Autoplay", "Reproducir al empezar"),
    ("Autostart", "Iniciar al empezar"),
    ("Base colour", "Color base"),
    ("Bottom", "Abajo"),
    ("Bounce", "Rebote"),
    ("Box", "Caja"),
    ("Camera", "Cámara"),
    (
        "Cannot find the editor's folder",
        "No se encuentra la carpeta del editor",
    ),
    ("Center", "Centro"),
    ("Centered", "Centrado"),
    ("Circle", "Círculo"),
    ("Close", "Cerrar"),
    ("Closed", "Cerrada"),
    ("Colour", "Color"),
    ("Columns", "Columnas"),
    (
        "Could not start the export",
        "No se pudo iniciar la exportación",
    ),
    ("Cube", "Cubo"),
    ("Dark", "Oscuro"),
    ("Dead zone", "Zona muerta"),
    ("Delete", "Eliminar"),
    ("Density", "Densidad"),
    ("Desktop", "Escritorio"),
    (
        "Drag to turn, Shift-drag to slide, scroll to zoom",
        "Arrastra para girar, Mayús+arrastrar para desplazar, rueda para acercar",
    ),
    ("Duplicate", "Duplicar"),
    ("Edit", "Editar"),
    ("Empty scene", "Escena vacía"),
    ("Energy", "Energía"),
    ("Export game", "Exportar juego"),
    ("Exported {}", "Exportado {}"),
    ("Exporting the game", "Exportando el juego"),
    ("Far", "Lejos"),
    ("Field of view", "Campo de visión"),
    ("File", "Archivo"),
    ("Filter", "Filtro"),
    ("Flip horizontally", "Voltear horizontalmente"),
    ("Flip vertically", "Voltear verticalmente"),
    ("Font", "Fuente"),
    ("Frame", "Fotograma"),
    ("Friction", "Fricción"),
    ("Game", "Juego"),
    ("Game view", "Vista del juego"),
    ("General", "General"),
    (
        "Give the layer a texture or a colour in the inspector",
        "Dale a la capa una textura o un color en el inspector",
    ),
    ("Gravity", "Gravedad"),
    ("Hide", "Ocultar"),
    ("Imported {}", "Importada {}"),
    ("Inputs", "Entradas"),
    ("Inspector", "Inspector"),
    ("Interface", "Interfaz"),
    (
        "Keep the banner on screen",
        "Mantener el banner en pantalla",
    ),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Kind", "Tipo"),
    ("Layer", "Capa"),
    ("Left", "Izquierda"),
    ("Light", "Claro"),
    ("Lighting", "Iluminación"),
    ("Line", "Línea"),
    ("Loading banner", "Banner de carga"),
    ("Loop", "Repetir"),
    ("Main menu", "Menú principal"),
    ("Main scene", "Escena principal"),
    ("Material", "Material"),
    ("Maximize", "Maximizar"),
    ("Mesh", "Malla"),
    ("Metallic", "Metálico"),
    ("Middle", "Medio"),
    ("Minimize", "Minimizar"),
    ("More properties", "Más propiedades"),
    ("Move (V)", "Mover (V)"),
    ("Move a tile layer", "Mover una capa de casillas"),
    ("Name", "Nombre"),
    ("Near", "Cerca"),
    ("New action", "Nueva acción"),
    ("No node matches", "Ningún nodo coincide"),
    ("Nodalia", "Nodalia"),
    ("Nothing is selected", "No hay nada seleccionado"),
    ("Off", "No"),
    ("One shot", "Una sola vez"),
    ("Open", "Abrir"),
    ("Opened {}", "Abierto {}"),
    ("Orbe scene", "Escena de Orbe"),
    ("Paint (B)", "Pintar (B)"),
    ("Paint tiles", "Pintar casillas"),
    (
        "Painting with the layer's colour",
        "Pintando con el color de la capa",
    ),
    ("Part of Nodalia · Creator", "Parte de Nodalia · Creator"),
    ("Physics", "Física"),
    ("Pixels", "Píxeles"),
    ("Plane", "Plano"),
    ("Play", "Jugar"),
    ("Play or stop", "Jugar o detener"),
    ("Playing", "Jugando"),
    ("Polygon", "Polígono"),
    ("Position", "Posición"),
    ("Preferences", "Preferencias"),
    ("Project", "Proyecto"),
    ("Project name", "Nombre del proyecto"),
    ("Project settings", "Ajustes del proyecto"),
    ("Properties", "Propiedades"),
    ("Radius", "Radio"),
    ("Rectangle", "Rectángulo"),
    ("Redo", "Rehacer"),
    ("Remove", "Quitar"),
    ("Reset", "Restablecer"),
    ("Restore", "Restaurar"),
    ("Right", "Derecha"),
    ("Rotation", "Rotación"),
    ("Roughness", "Rugosidad"),
    ("Rows", "Filas"),
    ("Save", "Guardar"),
    ("Save as", "Guardar como"),
    ("Save project", "Guardar proyecto"),
    (
        "Save the scene before exporting the game",
        "Guarda la escena antes de exportar el juego",
    ),
    ("Saved {}", "Guardado {}"),
    ("Scale", "Escala"),
    ("Scene", "Escena"),
    ("Scene file", "Archivo de escena"),
    ("Scene settings", "Ajustes de escena"),
    ("Scenes to import", "Escenas para importar"),
    ("Search nodes", "Buscar nodos"),
    ("Shape", "Forma"),
    ("Show", "Mostrar"),
    ("Size", "Tamaño"),
    ("Smart", "Inteligente"),
    ("Smooth", "Suave"),
    ("Solid", "Sólido"),
    ("Sound", "Sonido"),
    ("Source code", "Código fuente"),
    ("Sphere", "Esfera"),
    ("Sprite", "Sprite"),
    ("Starting…", "Iniciando…"),
    ("Stop", "Detener"),
    ("Stream", "Archivo"),
    ("System", "Sistema"),
    ("Text", "Texto"),
    ("Texture", "Textura"),
    ("The export stopped", "La exportación se detuvo"),
    (
        "The layer holds no more tiles",
        "La capa no admite más casillas",
    ),
    ("The player is missing: {}", "Falta el reproductor: {}"),
    (
        "The tile sheet is not loaded",
        "La hoja de casillas no está cargada",
    ),
    (
        "The tile sheet is smaller than one tile",
        "La hoja de casillas es menor que una casilla",
    ),
    (
        "The tile sheet is too large to show",
        "La hoja de casillas es demasiado grande para mostrarla",
    ),
    ("Theme", "Tema"),
    (
        "This platform has no player to export with",
        "Esta plataforma no tiene reproductor para exportar",
    ),
    ("Tile size", "Tamaño de casilla"),
    ("Tiles", "Casillas"),
    ("Timer", "Temporizador"),
    ("Tint", "Tinte"),
    ("Top", "Arriba"),
    ("Transform", "Transformación"),
    ("Undo", "Deshacer"),
    ("Unsaved changes", "Cambios sin guardar"),
    ("Until ready", "Hasta estar listo"),
    ("Untitled", "Sin título"),
    ("Value", "Valor"),
    ("Velocity", "Velocidad"),
    ("Version {}", "Versión {}"),
    ("Vertical", "Vertical"),
    ("Visible", "Visible"),
    ("Volume", "Volumen"),
    ("Wait time", "Tiempo de espera"),
    ("Website", "Sitio web"),
    ("Width", "Grosor"),
    ("Window controls", "Controles de ventana"),
    ("Words", "Palabras"),
    ("Wrap", "Ajuste"),
    ("Zoom", "Zoom"),
    ("files", "archivos"),
    ("notes", "avisos"),
];

/// The interface's language, for the shared banner's own texts.
pub fn language() -> &'static str {
    if spanish() {
        "es"
    } else {
        "en"
    }
}

/// Whether the interface should be Spanish: `ORBE_LANG`, then `LC_ALL`, `LC_MESSAGES`, `LANG`.
pub fn spanish() -> bool {
    ["ORBE_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .is_some_and(|v| v.to_ascii_lowercase().starts_with("es"))
}

/// `text` in the interface language.
pub fn tr(text: &str) -> String {
    translate(text, spanish())
}

/// `text` in Spanish when `es`, else as written.
pub fn translate(text: &str, es: bool) -> String {
    if es {
        if let Ok(i) = SPANISH.binary_search_by(|(k, _)| (*k).cmp(text)) {
            if let Some((_, v)) = SPANISH.get(i) {
                return (*v).to_string();
            }
        }
    }
    text.to_string()
}

/// Whether the Spanish table has `text`.
#[cfg(test)]
pub fn is_translated(text: &str) -> bool {
    SPANISH.binary_search_by(|(k, _)| (*k).cmp(text)).is_ok()
}

/// A text with one `{}` filled in.
pub fn tr_with(text: &str, arg: &str) -> String {
    tr(text).replacen("{}", arg, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_complete() {
        assert!(SPANISH.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(SPANISH.iter().all(|(_, es)| !es.is_empty()));
    }

    #[test]
    fn unknown_texts_stay_in_english() {
        assert_eq!(translate("Hello", true), "Hello");
        assert_eq!(translate("Undo", true), "Deshacer");
        assert_eq!(translate("Undo", false), "Undo");
    }
}
