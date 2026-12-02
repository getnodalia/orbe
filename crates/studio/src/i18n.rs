// SPDX-License-Identifier: MIT
//! Interface text. English is the key; Spanish comes from the sorted table below.

/// Spanish texts by their English key, sorted by key (a test checks it).
const SPANISH: &[(&str, &str)] = &[
    ("About {}", "Acerca de {}"),
    ("Active", "Activa"),
    ("Add action", "Añadir acción"),
    ("Add node", "Añadir nodo"),
    ("Add property", "Añadir propiedad"),
    ("Ambient light", "Luz ambiente"),
    ("Appearance", "Aspecto"),
    ("Autoplay", "Reproducir al empezar"),
    ("Base colour", "Color base"),
    ("Bounce", "Rebote"),
    ("Box", "Caja"),
    ("Camera", "Cámara"),
    ("Centered", "Centrado"),
    ("Circle", "Círculo"),
    ("Close", "Cerrar"),
    ("Colour", "Color"),
    ("Cube", "Cubo"),
    ("Dark", "Oscuro"),
    ("Dead zone", "Zona muerta"),
    ("Delete", "Eliminar"),
    ("Density", "Densidad"),
    ("Desktop", "Escritorio"),
    (
        "Drag to turn, Shift-drag to slide, scroll to zoom",
        "Arrastra para girar, Mayús y arrastra para desplazar, rueda para acercar",
    ),
    ("Duplicate", "Duplicar"),
    ("Edit", "Editar"),
    ("Energy", "Energía"),
    ("Far", "Lejos"),
    ("Field of view", "Campo de visión"),
    ("File", "Archivo"),
    ("Filter", "Filtro"),
    ("Friction", "Fricción"),
    ("Game", "Juego"),
    ("Game view", "Vista del juego"),
    ("Gravity", "Gravedad"),
    ("Inputs", "Entradas"),
    ("Inspector", "Inspector"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Kind", "Tipo"),
    ("Layer", "Capa"),
    ("Light", "Claro"),
    ("Lighting", "Iluminación"),
    ("Loop", "Repetir"),
    ("Main menu", "Menú principal"),
    ("Main scene", "Escena principal"),
    ("Material", "Material"),
    ("Maximize", "Maximizar"),
    ("Mesh", "Malla"),
    ("Metallic", "Metálico"),
    ("Minimize", "Minimizar"),
    ("More properties", "Más propiedades"),
    ("Name", "Nombre"),
    ("Near", "Cerca"),
    ("New action", "Nueva acción"),
    ("Nodalia", "Nodalia"),
    ("Nothing is selected", "No hay nada seleccionado"),
    ("Open", "Abrir"),
    ("Opened {}", "Abierto {}"),
    ("Orbe scene", "Escena de Orbe"),
    ("Part of Nodalia · Creator", "Parte de Nodalia · Creator"),
    ("Physics", "Física"),
    (
        "Pick a node in the scene or in the view",
        "Elige un nodo en la escena o en la vista",
    ),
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
    ("Redo", "Rehacer"),
    ("Remove", "Quitar"),
    ("Reset", "Restablecer"),
    ("Restore", "Restaurar"),
    ("Rotation", "Rotación"),
    ("Roughness", "Rugosidad"),
    ("Save", "Guardar"),
    ("Save as", "Guardar como"),
    ("Save project", "Guardar proyecto"),
    (
        "Save the scene first, so the project has a folder",
        "Guarda antes la escena, para que el proyecto tenga carpeta",
    ),
    ("Saved {}", "Guardado {}"),
    ("Scale", "Escala"),
    ("Scene", "Escena"),
    ("Scene file", "Archivo de escena"),
    ("Scene settings", "Ajustes de escena"),
    ("Shape", "Forma"),
    ("Size", "Tamaño"),
    ("Smooth", "Suave"),
    ("Sound", "Sonido"),
    ("Source code", "Código fuente"),
    ("Sphere", "Esfera"),
    ("Sprite", "Sprite"),
    ("Stop", "Detener"),
    (
        "Stop the game to edit the scene",
        "Detén el juego para editar la escena",
    ),
    ("Stream", "Archivo"),
    ("System", "Sistema"),
    ("Texture", "Textura"),
    ("Theme", "Tema"),
    ("Tint", "Tinte"),
    ("Transform", "Transformación"),
    ("Undo", "Deshacer"),
    ("Unsaved changes", "Cambios sin guardar"),
    ("Untitled", "Sin título"),
    ("Value", "Valor"),
    ("Velocity", "Velocidad"),
    ("Version {}", "Versión {}"),
    ("Visible", "Visible"),
    ("Volume", "Volumen"),
    ("Website", "Sitio web"),
    ("Window controls", "Controles de ventana"),
    ("Zoom", "Zoom"),
];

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
