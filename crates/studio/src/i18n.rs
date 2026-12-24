// SPDX-License-Identifier: MIT
//! Interface text. English is the key; Spanish comes from the sorted table below.

/// Spanish texts by their English key, sorted by key (a test checks it).
const SPANISH: &[(&str, &str)] = &[
    ("2D", "2D"),
    ("3D", "3D"),
    ("3D model", "Modelo 3D"),
    ("3D model from a file…", "Modelo 3D de un archivo…"),
    (
        "A body or area comes into this area",
        "Un cuerpo o área entra en esta área",
    ),
    (
        "A body or area leaves this area",
        "Un cuerpo o área sale de esta área",
    ),
    (
        "A direction from four actions",
        "Una dirección a partir de cuatro acciones",
    ),
    (
        "A number at random between two",
        "Un número al azar entre dos",
    ),
    (
        "A scene cannot hold itself",
        "Una escena no puede contenerse a sí misma",
    ),
    ("A script can call", "Un guion puede llamar a"),
    ("About {}", "Acerca de {}"),
    ("Active", "Activa"),
    ("Add action", "Añadir acción"),
    ("Add autoload", "Añadir carga automática"),
    ("Add key", "Añadir fotograma"),
    ("Add node", "Añadir nodo"),
    ("Add property", "Añadir propiedad"),
    ("Add to group", "Añadir al grupo"),
    ("Added {}", "Añadido {}"),
    ("Align", "Alineación"),
    ("Ambient light", "Luz ambiente"),
    (
        "An item of this list is chosen",
        "Se elige un elemento de esta lista",
    ),
    ("Angle", "Ángulo"),
    ("Animating", "Animando"),
    ("Animation", "Animación"),
    ("Another scene…", "Otra escena…"),
    ("Another tab is shown", "Se muestra otra pestaña"),
    ("Appearance", "Aspecto"),
    ("Area", "Área"),
    ("At rest", "En reposo"),
    ("Attenuation", "Atenuación"),
    ("Autoloads", "Cargas automáticas"),
    ("Autoplay", "Reproducir al empezar"),
    ("Autostart", "Iniciar al empezar"),
    ("Back", "Atrás"),
    ("Base colour", "Color base"),
    (
        "Before every physics step",
        "Antes de cada paso de la física",
    ),
    ("Body A", "Cuerpo A"),
    ("Body B", "Cuerpo B"),
    ("Both sides", "Por ambos lados"),
    ("Bottom", "Abajo"),
    ("Bottom edge", "Borde inferior"),
    ("Bounce", "Rebote"),
    ("Boundless ground", "Suelo sin fin"),
    ("Box", "Caja"),
    ("Call a function later", "Llama a una función más tarde"),
    (
        "Call a function of another script",
        "Llama a una función de otro guion",
    ),
    ("Calls and sounds", "Llamadas y sonidos"),
    ("Camera", "Cámara"),
    ("Can be seen", "Detectable"),
    ("Cancel", "Cancelar"),
    (
        "Cannot find the editor's folder",
        "No se encuentra la carpeta del editor",
    ),
    ("Capsule", "Cápsula"),
    ("Center", "Centro"),
    ("Centered", "Centrado"),
    (
        "Change a property of a node",
        "Cambia una propiedad de un nodo",
    ),
    ("Character", "Personaje"),
    ("Circle", "Círculo"),
    ("Close", "Cerrar"),
    ("Closed", "Cerrada"),
    ("Collision", "Colisión"),
    ("Colour", "Color"),
    ("Columns", "Columnas"),
    ("Connect", "Conectar"),
    ("Connect…", "Conectar…"),
    ("Convex solid", "Sólido convexo"),
    ("Conveyor", "Arrastre"),
    (
        "Could not start the export",
        "No se pudo iniciar la exportación",
    ),
    (
        "Create an animation to move the nodes beside this player",
        "Crea una animación para mover los nodos que acompañan a este reproductor",
    ),
    ("Cube", "Cubo"),
    ("Cylinder", "Cilindro"),
    ("Damping", "Freno"),
    ("Dark", "Oscuro"),
    ("Dead zone", "Zona muerta"),
    ("Delete", "Eliminar"),
    ("Delete animation", "Borrar animación"),
    ("Delete key", "Borrar fotograma"),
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
    ("Edit script", "Editar guion"),
    ("Empty a cell of a layer", "Vacía una casilla de una capa"),
    ("Empty scene", "Escena vacía"),
    ("End", "Fin"),
    ("Energy", "Energía"),
    (
        "Enter is pressed in this field",
        "Se pulsa Intro en este campo",
    ),
    ("Every frame", "En cada fotograma"),
    ("Expected {}", "Se esperaba {}"),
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
    ("First frame", "Primer fotograma"),
    ("Flip horizontally", "Voltear horizontalmente"),
    ("Flip vertically", "Voltear verticalmente"),
    ("Floats", "Flota"),
    ("Floor hold", "Agarre"),
    ("Following a path", "Recorrido"),
    ("Follows smoothly", "Suavizada"),
    ("Font", "Fuente"),
    ("Frame", "Fotograma"),
    ("Frames", "Fotogramas"),
    ("Frames per second", "Fotogramas por segundo"),
    ("Friction", "Fricción"),
    ("From", "Desde"),
    (
        "From -1 to 1 between two actions",
        "De -1 a 1 entre dos acciones",
    ),
    ("Frozen", "Congelado"),
    ("Function", "Función"),
    ("Functions", "Funciones"),
    ("Game", "Juego"),
    ("Game view", "Vista del juego"),
    ("General", "General"),
    (
        "Give the layer a texture or a colour in the inspector",
        "Dale a la capa una textura o un color en el inspector",
    ),
    (
        "Give the signal and the function a name",
        "Pon nombre a la señal y a la función",
    ),
    ("Go to another scene", "Pasa a otra escena"),
    ("Gravity", "Gravedad"),
    ("Group name", "Nombre del grupo"),
    ("Groups", "Grupos"),
    ("Height", "Altura"),
    ("Hide", "Ocultar"),
    ("Imported {}", "Importada {}"),
    ("Inputs", "Entradas"),
    ("Inspector", "Inspector"),
    ("Interface", "Interfaz"),
    ("Is on", "Está en"),
    ("It cannot be moved there", "No se puede mover ahí"),
    ("Joint", "Unión"),
    ("Jumps", "Saltos"),
    (
        "Keep the banner on screen",
        "Mantener el banner en pantalla",
    ),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Kind", "Tipo"),
    ("Landscape", "Relieve"),
    ("Last frame", "Último fotograma"),
    ("Layer", "Capa"),
    ("Left", "Izquierda"),
    ("Left edge", "Borde izquierdo"),
    ("Length", "Longitud"),
    ("Light", "Claro"),
    ("Lighting", "Iluminación"),
    ("Limited", "Con límites"),
    ("Line", "Línea"),
    ("Line {}", "Línea {}"),
    (
        "Listen to a signal of a node",
        "Escucha una señal de un nodo",
    ),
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
    ("Moment (s)", "Instante (s)"),
    ("More properties", "Más propiedades"),
    ("Motor", "Motor"),
    ("Move (V)", "Mover (V)"),
    (
        "Move a character, sliding along walls",
        "Mueve un personaje deslizando por las paredes",
    ),
    ("Move a tile layer", "Mover una capa de casillas"),
    ("Move to", "Mover a"),
    ("Move until something is hit", "Mueve hasta chocar con algo"),
    (
        "Moved; {} scenes updated",
        "Movido; {} escenas actualizadas",
    ),
    ("Moves", "Movimiento"),
    ("Name", "Nombre"),
    ("Near", "Cerca"),
    ("New", "Nueva"),
    ("New action", "Nueva acción"),
    ("New script", "Nuevo guion"),
    ("No errors", "Sin errores"),
    ("No node matches", "Ningún nodo coincide"),
    ("Nodalia", "Nodalia"),
    ("Node", "Nodo"),
    ("None", "Ninguna"),
    (
        "Nothing is connected to this node's signals",
        "Nada escucha las señales de este nodo",
    ),
    ("Nothing is selected", "No hay nada seleccionado"),
    ("Off", "No"),
    ("Offset", "Desplazamiento"),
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
    ("Parent", "Padre"),
    ("Part of Nodalia · Creator", "Parte de Nodalia · Creator"),
    ("Pass through", "Se atraviesan"),
    ("Path", "Camino"),
    ("Physics", "Física"),
    (
        "Pick a node in the scene or in the view",
        "Elige un nodo en la escena o en la vista",
    ),
    ("Pixels", "Píxeles"),
    ("Plane", "Plano"),
    ("Play", "Jugar"),
    ("Play on start", "Empezar sola"),
    ("Play or stop", "Jugar o detener"),
    ("Playing", "Jugando"),
    ("Plays", "Se mueve"),
    ("Polygon", "Polígono"),
    ("Position", "Posición"),
    ("Preferences", "Preferencias"),
    ("Project", "Proyecto"),
    ("Project name", "Nombre del proyecto"),
    ("Project settings", "Ajustes del proyecto"),
    ("Properties", "Propiedades"),
    ("Push a rigid body", "Empuja un cuerpo rígido"),
    ("Put a scene in the game", "Mete una escena en el juego"),
    ("Put a tile in a layer", "Pone una baldosa en una capa"),
    ("Put it in the open scene", "Meterla en la escena abierta"),
    ("Radius", "Radio"),
    ("Range", "Alcance"),
    ("Ray", "Rayo"),
    ("Reaches", "Alcance"),
    ("Read a property of a node", "Lee una propiedad de un nodo"),
    ("Rectangle", "Rectángulo"),
    ("Redo", "Rehacer"),
    ("Remove", "Quitar"),
    ("Remove a point", "Quitar un punto"),
    ("Rename", "Cambiar el nombre"),
    (
        "Renamed; {} scenes updated",
        "Nombre cambiado; escenas actualizadas: {}",
    ),
    ("Repeats", "Se repite"),
    ("Replace", "Reemplazar"),
    ("Replace all", "Reemplazar todo"),
    ("Replace with", "Reemplazar por"),
    ("Reset", "Restablecer"),
    ("Restore", "Restaurar"),
    ("Right", "Derecha"),
    ("Right click", "Clic derecho"),
    ("Right edge", "Borde derecho"),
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
        "Save the scene before renaming or moving files",
        "Guarda la escena antes de renombrar o mover archivos",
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
    ("Script", "Guion"),
    ("Search", "Buscar"),
    ("Search (Ctrl+F)", "Buscar (Ctrl+F)"),
    ("Search nodes", "Buscar nodos"),
    (
        "Seconds since the game began",
        "Segundos desde que empezó el juego",
    ),
    ("Segment", "Segmento"),
    (
        "Select a node beside the player to key it",
        "Selecciona un nodo junto al reproductor para animarlo",
    ),
    (
        "Select a node to write its script",
        "Selecciona un nodo para escribir su guion",
    ),
    (
        "Select a node, put the playhead on a moment and press Add key",
        "Selecciona un nodo, pon el cabezal en un momento y pulsa Añadir fotograma",
    ),
    ("Shadows", "Sombras"),
    ("Shape", "Forma"),
    ("Show", "Mostrar"),
    ("Signal", "Señal"),
    ("Signals", "Señales"),
    ("Size", "Tamaño"),
    ("Skip parent", "Sin el padre"),
    ("Smart", "Inteligente"),
    ("Smooth", "Suave"),
    ("Softness", "Blandura"),
    ("Solid", "Sólido"),
    ("Sound", "Sonido"),
    ("Source code", "Código fuente"),
    ("Speed", "Velocidad"),
    ("Sphere", "Esfera"),
    ("Spin", "Giro"),
    ("Sprite", "Sprite"),
    ("Start", "Inicio"),
    ("Starting…", "Iniciando…"),
    ("Starts at", "Empieza en"),
    ("Steepest", "Cuesta máx."),
    ("Steps", "Escalones"),
    ("Stiffness", "Rigidez"),
    ("Stop", "Detener"),
    ("Stop listening to it", "Deja de escucharla"),
    ("Straight", "Recta"),
    ("Stream", "Archivo"),
    ("Strength", "Fuerza"),
    ("Surface", "Superficie"),
    ("Swing", "Balanceo"),
    ("System", "Sistema"),
    ("Tab to write it", "Tab para escribirlo"),
    ("Take a node out of the game", "Quita un nodo del juego"),
    (
        "Take a property to a value over time",
        "Lleva una propiedad a un valor poco a poco",
    ),
    ("Tell whoever is connected", "Avisa a quien esté conectado"),
    ("Text", "Texto"),
    ("Texture", "Textura"),
    (
        "That file is not in the project",
        "Ese archivo no está en el proyecto",
    ),
    ("That name cannot be used", "Ese nombre no se puede usar"),
    ("The engine calls", "El motor llama a"),
    ("The export stopped", "La exportación se detuvo"),
    (
        "The first thing between two points",
        "Lo primero que hay entre dos puntos",
    ),
    (
        "The function {} is written twice",
        "La función {} está escrita dos veces",
    ),
    (
        "The layer holds no more tiles",
        "La capa no admite más casillas",
    ),
    (
        "The model's name cannot be used in a project",
        "El nombre del modelo no se puede usar en un proyecto",
    ),
    (
        "The navigation agent arrives",
        "El agente de navegación llega",
    ),
    ("The nodes of a group", "Los nodos de un grupo"),
    ("The player is missing: {}", "Falta el reproductor: {}"),
    (
        "The project file keeps its name",
        "El archivo del proyecto conserva su nombre",
    ),
    (
        "The project file stays where it is",
        "El archivo del proyecto no se mueve",
    ),
    ("The scene", "La escena"),
    (
        "The text of this field changes",
        "Cambia el texto de este campo",
    ),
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
        "There is already a file with that name",
        "Ya hay un archivo con ese nombre",
    ),
    ("This button is pressed", "Se pulsa este botón"),
    (
        "This button is switched",
        "Se activa o desactiva este botón",
    ),
    (
        "This folder has more files than are shown",
        "Esta carpeta tiene más archivos de los que se muestran",
    ),
    ("This node", "Este nodo"),
    (
        "This node is in no group",
        "Este nodo no está en ningún grupo",
    ),
    (
        "This platform has no player to export with",
        "Esta plataforma no tiene reproductor para exportar",
    ),
    (
        "This script comes from another engine and does not run here",
        "Este guion es de otro motor y aquí no se ejecuta",
    ),
    (
        "This slider or bar changes",
        "Cambia este deslizador o barra",
    ),
    ("This timer runs out", "Este temporizador termina"),
    ("Tile size", "Tamaño de casilla"),
    ("Tiles", "Casillas"),
    ("Timeline", "Línea de tiempo"),
    ("Timer", "Temporizador"),
    ("Tint", "Tinte"),
    ("To", "Hasta"),
    ("Top", "Arriba"),
    ("Top edge", "Borde superior"),
    ("Top radius", "Radio superior"),
    ("Transform", "Transformación"),
    ("Turns from", "Gira desde"),
    ("Turns to", "Gira hasta"),
    ("Turns with the path", "Gira con el camino"),
    ("Twist", "Torsión"),
    ("Undo", "Deshacer"),
    ("Unexpected character {}", "Carácter inesperado {}"),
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
    (
        "When the node enters the game",
        "Cuando el nodo entra en el juego",
    ),
    ("Where the pointer is", "Dónde está el puntero"),
    (
        "Whether a character stands on the floor",
        "Si el personaje está en el suelo",
    ),
    ("Whether an action is held", "Si una acción está pulsada"),
    (
        "Whether an action was just pressed",
        "Si una acción se acaba de pulsar",
    ),
    (
        "Whether an action was just released",
        "Si una acción se acaba de soltar",
    ),
    ("Whether there is a node there", "Si hay un nodo ahí"),
    ("While playing, {}", "Al jugar, {}"),
    ("Width", "Grosor"),
    ("Window controls", "Controles de ventana"),
    ("Words", "Palabras"),
    ("Wrap", "Ajuste"),
    ("Write its own script", "Escribirle un guion propio"),
    ("Write to the output", "Escribe en la salida"),
    ("Zoom", "Zoom"),
    ("a function name", "el nombre de una función"),
    ("a loop variable", "la variable del bucle"),
    ("a name after `.`", "un nombre después de `.`"),
    ("a node that is gone", "un nodo que ya no está"),
    ("a parameter name", "el nombre de un parámetro"),
    ("a variable name", "el nombre de una variable"),
    ("animation", "animación"),
    ("bad number", "Número no válido"),
    ("cannot assign to this", "Aquí no se puede asignar"),
    (
        "expected `,` or a closing bracket",
        "Se esperaba `,` o cerrar el paréntesis",
    ),
    ("expected an expression", "Se esperaba una expresión"),
    (
        "expected the end of the statement",
        "Se esperaba el final de la instrucción",
    ),
    ("files", "archivos"),
    (
        "functions can only be defined at the top level",
        "Las funciones solo se definen fuera de otras",
    ),
    ("integer is too large", "El número es demasiado grande"),
    ("missing `}`", "Falta `}`"),
    ("nested too deeply", "Hay demasiados niveles anidados"),
    ("notes", "avisos"),
    ("script is too large", "El guion es demasiado grande"),
    ("string literal is too long", "El texto es demasiado largo"),
    ("unknown escape", "Secuencia de escape desconocida"),
    ("unterminated string", "Falta cerrar las comillas"),
    ("{} has no script yet", "{} aún no tiene guion"),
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
