// SPDX-License-Identifier: MIT
//! Interface text. English is the key; Spanish comes from the sorted table below.

/// Spanish texts by their English key, sorted by key (a test checks it).
const SPANISH: &[(&str, &str)] = &[
    ("About {}", "Acerca de {}"),
    ("Add action", "Añadir acción"),
    ("Add node", "Añadir nodo"),
    ("Appearance", "Aspecto"),
    ("Close", "Cerrar"),
    ("Dark", "Oscuro"),
    ("Dead zone", "Zona muerta"),
    ("Delete", "Eliminar"),
    ("Desktop", "Escritorio"),
    (
        "Drag to turn, Shift-drag to slide, scroll to zoom",
        "Arrastra para girar, Mayús y arrastra para desplazar, rueda para acercar",
    ),
    ("Duplicate", "Duplicar"),
    ("Edit", "Editar"),
    ("File", "Archivo"),
    ("Game", "Juego"),
    ("Game view", "Vista del juego"),
    ("Inputs", "Entradas"),
    ("Inspector", "Inspector"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Kind", "Tipo"),
    ("Light", "Claro"),
    ("Main menu", "Menú principal"),
    ("Main scene", "Escena principal"),
    ("Maximize", "Maximizar"),
    ("Minimize", "Minimizar"),
    ("Name", "Nombre"),
    ("New action", "Nueva acción"),
    ("Nodalia", "Nodalia"),
    ("Nothing is selected", "No hay nada seleccionado"),
    ("Open", "Abrir"),
    ("Opened {}", "Abierto {}"),
    ("Orbe scene", "Escena de Orbe"),
    ("Part of Nodalia · Creator", "Parte de Nodalia · Creator"),
    ("Play", "Jugar"),
    ("Play or stop", "Jugar o detener"),
    ("Playing", "Jugando"),
    ("Preferences", "Preferencias"),
    ("Project", "Proyecto"),
    ("Project name", "Nombre del proyecto"),
    ("Project settings", "Ajustes del proyecto"),
    ("Properties", "Propiedades"),
    ("Redo", "Rehacer"),
    ("Remove", "Quitar"),
    ("Restore", "Restaurar"),
    ("Save", "Guardar"),
    ("Save as", "Guardar como"),
    ("Save project", "Guardar proyecto"),
    (
        "Save the scene first, so the project has a folder",
        "Guarda antes la escena, para que el proyecto tenga carpeta",
    ),
    ("Saved {}", "Guardado {}"),
    ("Scene", "Escena"),
    ("Scene file", "Archivo de escena"),
    ("Source code", "Código fuente"),
    ("Stop", "Detener"),
    (
        "Stop the game to edit the scene",
        "Detén el juego para editar la escena",
    ),
    ("System", "Sistema"),
    ("Theme", "Tema"),
    ("Undo", "Deshacer"),
    ("Unsaved changes", "Cambios sin guardar"),
    ("Untitled", "Sin título"),
    ("Value", "Valor"),
    ("Version {}", "Versión {}"),
    ("Website", "Sitio web"),
    ("Window controls", "Controles de ventana"),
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
