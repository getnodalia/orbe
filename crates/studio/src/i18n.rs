// SPDX-License-Identifier: MIT
//! Interface text. English is the key; Spanish comes from the sorted table below.

/// Spanish texts by their English key, sorted by key (a test checks it).
const SPANISH: &[(&str, &str)] = &[
    ("2D", "2D"),
    ("3D", "3D"),
    ("3D model", "Modelo 3D"),
    ("3D model from a file…", "Modelo 3D de un archivo…"),
    (
        "A scene cannot hold itself",
        "Una escena no puede contenerse a sí misma",
    ),
    ("About {}", "Acerca de {}"),
    ("Active", "Activa"),
    ("Add action", "Añadir acción"),
    ("Add node", "Añadir nodo"),
    ("Add property", "Añadir propiedad"),
    ("Added {}", "Añadido {}"),
    ("Align", "Alineación"),
    ("Ambient light", "Luz ambiente"),
    ("Angle", "Ángulo"),
    ("Another scene…", "Otra escena…"),
    ("Appearance", "Aspecto"),
    ("Area", "Área"),
    ("At rest", "En reposo"),
    ("Attenuation", "Atenuación"),
    ("Autoplay", "Reproducir al empezar"),
    ("Autostart", "Iniciar al empezar"),
    ("Back", "Atrás"),
    ("Base colour", "Color base"),
    ("Body A", "Cuerpo A"),
    ("Body B", "Cuerpo B"),
    ("Both sides", "Por ambos lados"),
    ("Bottom", "Abajo"),
    ("Bounce", "Rebote"),
    ("Boundless ground", "Suelo sin fin"),
    ("Box", "Caja"),
    ("Camera", "Cámara"),
    ("Can be seen", "Detectable"),
    (
        "Cannot find the editor's folder",
        "No se encuentra la carpeta del editor",
    ),
    ("Capsule", "Cápsula"),
    ("Center", "Centro"),
    ("Centered", "Centrado"),
    ("Character", "Personaje"),
    ("Circle", "Círculo"),
    ("Close", "Cerrar"),
    ("Closed", "Cerrada"),
    ("Collision", "Colisión"),
    ("Colour", "Color"),
    ("Columns", "Columnas"),
    ("Convex solid", "Sólido convexo"),
    ("Conveyor", "Arrastre"),
    (
        "Could not start the export",
        "No se pudo iniciar la exportación",
    ),
    ("Cube", "Cubo"),
    ("Cylinder", "Cilindro"),
    ("Damping", "Freno"),
    ("Dark", "Oscuro"),
    ("Dead zone", "Zona muerta"),
    ("Delete", "Eliminar"),
    ("Depth", "Fondo"),
    ("Desktop", "Escritorio"),
    ("Disabled", "Desactivada"),
    ("Distance", "Distancia"),
    (
        "Double-click to add to the scene",
        "Doble clic para añadir a la escena",
    ),
    ("Double-click to open", "Doble clic para abrir"),
    (
        "Drag to turn, Shift-drag to slide, scroll to zoom",
        "Arrastra para girar, Mayús+arrastrar para desplazar, rueda para acercar",
    ),
    ("Duplicate", "Duplicar"),
    ("Edge fade", "Borde suave"),
    ("Edges", "Bordes"),
    ("Edit", "Editar"),
    ("Empty scene", "Escena vacía"),
    ("End", "Fin"),
    ("Energy", "Energía"),
    ("Export game", "Exportar juego"),
    (
        "Export the model as a .glb file, or move it into the project",
        "Exporta el modelo como .glb o muévelo dentro del proyecto",
    ),
    ("Exported {}", "Exportado {}"),
    ("Exporting the game", "Exportando el juego"),
    ("Far", "Lejos"),
    ("Field of view", "Campo de visión"),
    ("File", "Archivo"),
    ("Files", "Archivos"),
    ("Filter", "Filtro"),
    ("Flip horizontally", "Voltear horizontalmente"),
    ("Flip vertically", "Voltear verticalmente"),
    ("Floats", "Flota"),
    ("Floor hold", "Agarre"),
    ("Font", "Fuente"),
    ("Frame", "Fotograma"),
    ("Friction", "Fricción"),
    ("From", "Desde"),
    ("Frozen", "Congelado"),
    ("Game", "Juego"),
    ("Game view", "Vista del juego"),
    ("General", "General"),
    (
        "Give the layer a texture or a colour in the inspector",
        "Dale a la capa una textura o un color en el inspector",
    ),
    ("Gravity", "Gravedad"),
    ("Height", "Altura"),
    ("Hide", "Ocultar"),
    ("Imported {}", "Importada {}"),
    ("Inputs", "Entradas"),
    ("Inspector", "Inspector"),
    ("Interface", "Interfaz"),
    ("Is on", "Está en"),
    ("Joint", "Unión"),
    (
        "Keep the banner on screen",
        "Mantener el banner en pantalla",
    ),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Kind", "Tipo"),
    ("Landscape", "Relieve"),
    ("Layer", "Capa"),
    ("Left", "Izquierda"),
    ("Length", "Longitud"),
    ("Light", "Claro"),
    ("Lighting", "Iluminación"),
    ("Limited", "Con límites"),
    ("Line", "Línea"),
    ("Loading banner", "Banner de carga"),
    ("Looks at", "Mira a"),
    ("Loop", "Repetir"),
    ("Made of", "Hecho de"),
    ("Main menu", "Menú principal"),
    ("Main scene", "Escena principal"),
    ("Margin", "Margen"),
    ("Mass", "Masa"),
    ("Material", "Material"),
    ("Maximize", "Maximizar"),
    ("Mesh", "Malla"),
    ("Metallic", "Metálico"),
    ("Middle", "Medio"),
    ("Minimize", "Minimizar"),
    ("More properties", "Más propiedades"),
    ("Motor", "Motor"),
    ("Move (V)", "Mover (V)"),
    ("Move a tile layer", "Mover una capa de casillas"),
    ("Moves", "Movimiento"),
    ("Name", "Nombre"),
    ("Near", "Cerca"),
    ("New action", "Nueva acción"),
    ("No node matches", "Ningún nodo coincide"),
    ("Nodalia", "Nodalia"),
    ("Nothing is selected", "No hay nada seleccionado"),
    ("Off", "No"),
    ("One shot", "Una sola vez"),
    ("One way", "Un solo sentido"),
    ("Open", "Abrir"),
    ("Opened {}", "Abierto {}"),
    ("Orbe scene", "Escena de Orbe"),
    ("Output", "Salida"),
    ("Paint (B)", "Pintar (B)"),
    ("Paint tiles", "Pintar casillas"),
    (
        "Painting with the layer's colour",
        "Pintando con el color de la capa",
    ),
    ("Part of Nodalia · Creator", "Parte de Nodalia · Creator"),
    ("Pass through", "Se atraviesan"),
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
    ("Put it in the open scene", "Meterla en la escena abierta"),
    ("Radius", "Radio"),
    ("Range", "Alcance"),
    ("Ray", "Rayo"),
    ("Reaches", "Alcance"),
    ("Rectangle", "Rectángulo"),
    ("Redo", "Rehacer"),
    ("Remove", "Quitar"),
    ("Remove a point", "Quitar un punto"),
    ("Reset", "Restablecer"),
    ("Restore", "Restaurar"),
    ("Right", "Derecha"),
    ("Right click", "Clic derecho"),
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
    (
        "Save the scene before opening another one",
        "Guarda la escena antes de abrir otra",
    ),
    (
        "Save the scene first, so the model has a project to go in",
        "Guarda antes la escena, para que el modelo tenga un proyecto",
    ),
    (
        "Save the scene to see its project's files",
        "Guarda la escena para ver los archivos de su proyecto",
    ),
    ("Saved {}", "Guardado {}"),
    ("Scale", "Escala"),
    ("Scene", "Escena"),
    ("Scene file", "Archivo de escena"),
    ("Scene inside", "Escena dentro"),
    ("Scene settings", "Ajustes de escena"),
    ("Scenes to import", "Escenas para importar"),
    ("Search nodes", "Buscar nodos"),
    ("Segment", "Segmento"),
    ("Shadows", "Sombras"),
    ("Shape", "Forma"),
    ("Show", "Mostrar"),
    ("Size", "Tamaño"),
    ("Skip parent", "Sin el padre"),
    ("Smart", "Inteligente"),
    ("Smooth", "Suave"),
    ("Softness", "Blandura"),
    ("Solid", "Sólido"),
    ("Sound", "Sonido"),
    ("Source code", "Código fuente"),
    ("Sphere", "Esfera"),
    ("Spin", "Giro"),
    ("Sprite", "Sprite"),
    ("Start", "Inicio"),
    ("Starting…", "Iniciando…"),
    ("Starts at", "Empieza en"),
    ("Steepest", "Cuesta máx."),
    ("Stiffness", "Rigidez"),
    ("Stop", "Detener"),
    ("Stream", "Archivo"),
    ("Strength", "Fuerza"),
    ("Surface", "Superficie"),
    ("Swing", "Balanceo"),
    ("System", "Sistema"),
    ("Text", "Texto"),
    ("Texture", "Textura"),
    ("The export stopped", "La exportación se detuvo"),
    (
        "The layer holds no more tiles",
        "La capa no admite más casillas",
    ),
    (
        "The model's name cannot be used in a project",
        "El nombre del modelo no se puede usar en un proyecto",
    ),
    ("The player is missing: {}", "Falta el reproductor: {}"),
    ("The scene", "La escena"),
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
        "There are too many models with that name",
        "Hay demasiados modelos con ese nombre",
    ),
    (
        "This folder has more files than are shown",
        "Esta carpeta tiene más archivos de los que se muestran",
    ),
    (
        "This platform has no player to export with",
        "Esta plataforma no tiene reproductor para exportar",
    ),
    ("Tile size", "Tamaño de casilla"),
    ("Tiles", "Casillas"),
    ("Timer", "Temporizador"),
    ("Tint", "Tinte"),
    ("To", "Hasta"),
    ("Top", "Arriba"),
    ("Top radius", "Radio superior"),
    ("Transform", "Transformación"),
    ("Turns from", "Gira desde"),
    ("Turns to", "Gira hasta"),
    ("Twist", "Torsión"),
    ("Undo", "Deshacer"),
    ("Unsaved changes", "Cambios sin guardar"),
    ("Until ready", "Hasta estar listo"),
    ("Untitled", "Sin título"),
    ("Untitled scene", "Escena sin título"),
    ("Upright", "Sin girar"),
    (
        "Use Add node to start building your game.",
        "Usa Añadir nodo para empezar a construir tu juego.",
    ),
    ("Value", "Valor"),
    ("Velocity", "Velocidad"),
    ("Version {}", "Versión {}"),
    ("Vertical", "Vertical"),
    ("Visible", "Visible"),
    ("Volume", "Volumen"),
    ("Wait time", "Tiempo de espera"),
    ("Walks", "Camina"),
    ("Way out", "Salida"),
    ("Website", "Sitio web"),
    (
        "What the game prints appears here",
        "Aquí aparece lo que escribe el juego",
    ),
    ("Width", "Grosor"),
    ("Window controls", "Controles de ventana"),
    ("Words", "Palabras"),
    ("Wrap", "Ajuste"),
    ("Zoom", "Zoom"),
    ("files", "archivos"),
    ("notes", "avisos"),
    (
        "{}: the file is too large",
        "{}: el archivo es demasiado grande",
    ),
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
