## Español

### Novedades

- **Formas que se recortan (CSG).** Une, interseca y resta cajas, esferas, cilindros, anillos, polígonos y mallas para montar niveles y objetos en el propio editor.
- **Rampas de partículas.** Las partículas pueden recorrer una rampa de colores, nacer con colores distintos y seguir una curva de tamaño; las escenas importadas conservan las suyas.
- **Asistente de IA en el editor nuevo.** Un panel de chat con tu propia clave (Claude, ChatGPT, Gemini o un modelo local) que monta la escena, escribe guiones, conecta señales, mira el resultado y prueba el juego; cada cambio se deshace con un paso. No abre, guarda ni exporta archivos. Con `orbe-studio --mcp`, tus agentes hacen lo mismo si lo permites en Preferencias.
- **30 idiomas en el nuevo editor.** El editor en Rust habla los idiomas de toda la suite y sigue el idioma del sistema (o `ORBE_LANG`). Son traducciones automáticas sin revisión de hablantes nativos.
- **Luces 2D con sombras e imágenes SVG.** Las luces iluminan la escena, los `LightOccluder2D` proyectan sombras, y los dibujos SVG se usan como cualquier imagen.
- **Sonido y partículas en 3D.** `AudioStreamPlayer3D` se oye desde la cámara y `CPUParticles3D` llena las escenas de partículas iluminadas.
- **Más nodos que funcionan.** `Sprite3D` y `Label3D` ponen imágenes y texto en el mundo, `SpringArm3D` acerca la cámara al chocar, `RemoteTransform` mueve otro nodo y los sprites animados guardan varias animaciones con nombre. `Path3D` mueve cosas por un recorrido, las imágenes y textos 3D pueden mirar a la cámara, las áreas detectan tiles sólidos y los materiales pueden brillar con luz propia. Un `WorldEnvironment` pone cielo, luz ambiente, niebla, exposición y resplandor a las escenas 3D. Los modelos glTF muestran sus mapas de relieve, rugosidad, metal y brillo, y el cubo, la esfera y las demás formas propias admiten una imagen y un relieve. Una malla o un modelo entero se hace sólido con un botón. Los guiones guardan y cargan datos de la partida y tienen las llamadas habituales sobre textos y listas. Los mandos funcionan en Linux. `GPUParticles2D` y `GPUParticles3D` también emiten, incluso en escenas importadas. Los fondos en paralaje se repiten y se mueven solos. Los sonidos tienen tono y buses con volumen propio (`set_bus_volume`). Los guiones tienen `match` para elegir según un valor. El editor de guiones muestra qué recibe cada función mientras la escribes. Las transiciones pueden pasarse, rebotar y vibrar como un muelle (`back_out`, `bounce_out`, `elastic_out`). Los recorridos curvos y los mapas de tiles de las escenas importadas conservan su forma. En la vista 2D puedes elegir varios nodos con un recuadro, moverlos juntos y ver la cuadrícula al ajustar con Ctrl.
- **Multijugador.** Un jugador abre la partida con `net_host` y los demás se unen con `net_join`; se envían valores con `net_send` y el motor avisa con `_peer_joined`, `_peer_left` y `_net_message`. Va por TCP y sin cifrado: pensado para redes de confianza.
- **Listas de selección múltiple.** `ItemList` admite `select_mode`: con `Ctrl` y `Mayús`, o marcando con cada clic, y avisa con `_multi_selected`.
- **Curvas de tonos.** `WorldEnvironment` admite Reinhard, cinematográfica y ACES, para que las luces fuertes no se quemen.
- **Iconos en listas y árboles.** Cada fila puede llevar una imagen (`item_<n>/icon`).
- Icono nuevo, dibujado por Nodalia. En Preferencias puedes cambiarlo por otros dos dibujos.
- **Clases en los guiones.** `class` con campos, métodos, `init` y `extends`, para dar forma a enemigos, objetos o inventarios.
- **Paneles a tu gusto.** El menú Ver oculta o muestra el panel de escena y el inspector, los cambia de lado o deja solo la vista (Ctrl+1, Ctrl+2, Ctrl+Mayús+F). El editor lo recuerda.
- **Efectos de sonido.** Un guion pone filtros (paso bajo y alto), eco o reverberación en un bus con `set_bus_effect`, o en todo con `Master`.
- **Curvas suaves.** Los caminos (`Path2D`, `Path3D`) y las líneas (`Line2D`) pueden curvarse pasando por sus puntos con la opción **Curva suave**.
- **Fundido entre animaciones.** Al cambiar la animación de un modelo, la nueva puede entrar poco a poco (**Fundido**).
- **Juegos en varios idiomas.** El proyecto señala un CSV de traducciones (Ajustes del proyecto, Traducciones) y los guiones piden cada texto con `tr`, cambian de idioma con `set_locale` y lo preguntan con `locale`.
- **Barras con imágenes.** `TextureProgressBar` llena su imagen desde un lado, desde el centro o girando (para barras de vida y esperas circulares), con fondo, marco y tintes.
- **Texto con formato.** `RichTextLabel` entiende BBCode (`[b]`, `[u]`, `[s]`, `[color]`, `[center]`, `[right]`, `[br]`), ajusta las líneas y puede escribirse letra a letra.
- **Sprites animados en 3D.** `AnimatedSprite3D` reproduce sus secuencias de imágenes en el espacio. Además, las imágenes que solo nombran los fotogramas de una secuencia ya se cargan en el editor y en el juego exportado (antes salían en blanco).
- **Rendimiento a la vista.** Ver, Rendimiento muestra mientras juegas los fotogramas por segundo, el tiempo de fotograma y de juego y el número de nodos.
- **Barras de desplazamiento.** `HScrollBar` y `VScrollBar` sueltas se arrastran, avanzan por páginas y avisan con `_value_changed`.
- **Cielos panorámicos.** Un `WorldEnvironment` puede usar una imagen equirrectangular como cielo (**Panorámica**), también al importar un proyecto.
- **Marcadores y oyentes.** Nuevos nodos `Marker2D`, `Marker3D`, `AudioListener2D` y `AudioListener3D`; un oyente marcado como **Se oye aquí** oye en lugar de la cámara.
- **Diálogos.** `AcceptDialog` y `ConfirmationDialog` muestran título, mensaje y botones; mientras se ven, solo responden ellos, y avisan con `_confirmed` y `_canceled` (Enter acepta, Escape cancela).
Los mapas de baldosas dibujan las baldosas volteadas y giradas de los proyectos importados.
Los límites de desplazamiento de `ParallaxBackground` se aplican.
`RichTextLabel` dibuja el texto en cursiva con `[i]`.
Un `CanvasLayer` se puede girar y escalar, además de desplazar.
Las imágenes de las formas 3D integradas se pueden repetir y desplazar.
`SubViewportContainer` muestra su `SubViewport` con su propia cámara: sirve para un minimapa o una segunda vista.
Las traducciones también se leen de ficheros `.po` de gettext, uno por idioma.
Los ajustes del proyecto tienen buses de audio con el volumen al que empieza cada uno.
Ver, Rendimiento muestra una gráfica de los últimos fotogramas y los scripts que más tiempo consumen.
Los scripts pueden recorrer los hijos de un nodo con `children`.
`CodeEdit` funciona: números de línea, sangría con Tab y sangría automática al pulsar Intro.
Los scripts pueden girar un nodo 2D o 3D hacia un punto con `look_at` y girar entre dos ángulos por el camino corto con `lerp_angle`.
**Plurales en las traducciones.** `tr_n(clave, cantidad)` elige la forma que pide cada idioma.
**Curvas y degradados a la vista.** El tamaño a lo largo de la vida de las partículas se edita arrastrando puntos en una gráfica, y sus colores se ven en una franja.
**`ColorPicker` en la escena.** El panel de color se puede colocar dentro de la interfaz, no solo abrirlo desde un botón.
**Joystick en pantalla.** `VirtualJoystick` mantiene cuatro acciones con la fuerza con la que se empuja.
**Objetos sujetos a un hueso.** `BoneAttachment3D` sigue el hueso `bone_name` del modelo de su padre, con su animación.
**Textos en los scripts.** `format`, `pad_zeros` y `repeat`.
**Más matemáticas en los scripts.** `move_toward`, `snapped`, `wrap`, `smoothstep`, `exp`, `log`, arcos y conversión de grados y radianes.
**Mapas de bloques 3D.** `GridMap` coloca una forma en las celdas de una rejilla y se puede pisar; las listas de celdas e instancias se editan en el inspector.
**Clases compartidas.** Las clases declaradas en los scripts de los autoloads se pueden usar desde cualquier script.
**Peticiones web completas.** `request` acepta método (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`) y cabeceras propias.
**Textos traducidos solos.** Si un texto de un control (etiqueta, botón, menú, pestaña, diálogo…) es una clave de la tabla de traducciones, el juego muestra su traducción (`auto_translate_mode` lo desactiva).
**Llamadas remotas.** `net_call` ejecuta en otro jugador una función `rpc_…` de un nodo; ninguna otra se puede llamar desde fuera.
**Eventos en los scripts.** `_input(event)` recibe cada tecla, botón, movimiento del puntero y eje del mando.
**Enlaces.** `LinkButton` abre su `uri` web en el navegador, y los enlaces de Acerca de en el editor ahora se abren.
**Sonidos en pausa.** Al pausar el juego (o con `process_mode`), los sonidos que ya sonaban se detienen y siguen por donde iban al reanudar.
**Aparición en red.** Un `MultiplayerSpawner` crea y quita en los invitados las escenas de `spawnable_scenes` que el anfitrión genera bajo `spawn_path`.
**Sincronización en red.** Un `MultiplayerSynchronizer` mantiene en los invitados las propiedades que indica `properties` tal como las tiene el anfitrión.
**Fondos con parallax.** `ParallaxBackground` y `ParallaxLayer` mueven cada capa a su ritmo con la cámara y la repiten con `motion_mirroring`.
**Repetición de mallas.** `MultiMeshInstance3D` dibuja una malla en cada posición de `instances` compartiendo sus triángulos, y `MultiMeshInstance2D` hace lo mismo con una imagen.
**Ventanas emergentes.** `PopupPanel` se muestra sobre el juego y se cierra al pulsar fuera o con Escape, avisando con `popup_hide`.
**Avisos en pantalla en 3D.** `VisibleOnScreenNotifier3D` y `VisibleOnScreenEnabler3D` saben si la cámara ve su caja.
**TabBar y LinkButton.** `TabBar` se dibuja y cambia de pestaña con ratón y teclado; `LinkButton` se ve como un enlace.
**Selector de color.** `ColorPickerButton` abre un panel con saturación y brillo, tono y opacidad, y avisa con `color_changed`.
**Barra de menús.** `MenuBar` muestra en fila los `PopupMenu` que contiene, con ratón y teclado.
**Sonido MP3.** Los juegos reproducen archivos MP3 además de WAV y Ogg. Orbe pide ahora Rust 1.89 o posterior para compilarse.
**Imágenes WebP.** Las texturas pueden ser WebP, con o sin pérdida.
**Peticiones web.** Los scripts piden a un servidor con un nodo `HTTPRequest` (para clasificaciones o contenido en línea) y leen JSON con `parse_json`.
**Esqueletos 2D.** Los polígonos (`Polygon2D`) se deforman siguiendo los huesos (`Bone2D`) de un `Skeleton2D` según sus pesos, para animar personajes por partes sin cortes.
**ReferenceRect.** Un marco de guía que se ve en el editor (y en el juego si desactivas `editor_only`).
**VisibleOnScreenEnabler2D.** Detiene un nodo mientras está fuera de la pantalla y lo despierta al verlo, para que los enemigos lejanos no gasten tiempo.
**Contenedor plegable (FoldableContainer).** Un panel con título que se pliega con un clic o con Intro y oculta lo que contiene.
**Ajuste de línea en TextEdit.** Con `wrap_mode` las líneas largas se parten en los espacios y el cursor, el ratón y las flechas van por las filas que se ven.
**Botones táctiles.** `TouchScreenButton` pone en pantalla un botón que mantiene pulsada una acción de entrada mientras se toca, con sus señales `_pressed` y `_released` y su textura de pulsado.
**Pausa.** Los guiones paran y reanudan la partida con `pause(true)` y lo preguntan con `paused()`. Cada nodo decide qué hace con `process_mode` (heredar, pararse, moverse solo en pausa, siempre o nunca), así un menú de pausa sigue respondiendo.

## English

### What's new

- **AI assistant in the new editor.** A chat panel with your own key (Claude, ChatGPT, Gemini or a local model) that builds the scene, writes scripts, wires signals, looks at the result and tries the game; each change is one Undo step. It cannot open, save or export files. With `orbe-studio --mcp` your agents can do the same, once you allow it in Preferences.
- **30 languages in the new editor.** The Rust editor speaks every language of the suite and follows the system language (or `ORBE_LANG`). The translations are automated drafts without native review.
- **2D lights with shadows, and SVG pictures.** Lights shine on the scene, `LightOccluder2D` nodes cast shadows, and SVG drawings work like any picture.
- **Sound and particles in 3D.** `AudioStreamPlayer3D` is heard from the camera, and `CPUParticles3D` fills scenes with lit particles.
- **Shapes that cut each other (CSG).** Join, cross and carve boxes, spheres, cylinders, rings, polygons and meshes to build levels and props right in the editor.
- **Particle ramps.** Particles can run through a ramp of colours, be born in different colours and follow a size curve, and imported scenes keep theirs.
- **Vehicles.** A `VehicleBody3D` drives, brakes and steers on its wheels, with springs that hold it off the ground.
- **More from labels.** A `Label` can clip, end in an ellipsis, limit its lines, write in capitals and type its text out.
- **Offsets for paths and cameras.** Path followers take `h_offset` and `v_offset`, and a `Camera2D` its drag offsets.
- **Nine-patch panels.** `NinePatchRect` can repeat its edges and cut its picture from a larger one.
- **Imported sprite animations.** `AnimatedSprite2D` nodes from other projects keep their named animations and play them.
- **Extra values in connections.** `connect("Button", "pressed", "choose", ["left"])` hands them to the function, and imported text scenes keep theirs.
- **Several players with gamepads.** `Pad2:0` and `Pad2Axis:0-` bind to one pad alone; the plain names still hear them all.
- **Shape keys by hand.** A model's shape keys can be set in the inspector or from a script with `shape_weights`.
- **Arguments in animation calls.** A key that calls a function takes what it passes to it, typed as `hit(10, "fire")`.
- **More nodes that work.** `Sprite3D` and `Label3D` put pictures and text in the world, `SpringArm3D` pulls the camera in at walls, `RemoteTransform` moves another node, and animated sprites keep several named animations. `Path3D` moves things along a route, 3D pictures and text can face the camera, areas see solid tiles and materials can glow. A `WorldEnvironment` gives 3D scenes a sky, ambient light, fog, exposure and bloom. glTF models show their normal, roughness, metal and glow maps, and the built-in shapes take a picture and a relief map. A mesh or a whole model becomes solid ground with one button. Scripts save and load game data, and have the usual calls on texts and lists. Gamepads work on Linux. `GPUParticles2D` and `GPUParticles3D` emit too, also in imported scenes. Parallax backgrounds repeat and move by themselves. Sounds have a pitch and buses with their own volume (`set_bus_volume`). Scripts have `match` to choose by a value. The script editor shows what each function takes while you write it. Tweens can overshoot, bounce and spring (`back_out`, `bounce_out`, `elastic_out`). Curved paths and tile maps of imported scenes keep their shape. In the 2D view you can pick several nodes with a box, move them together and see the grid while snapping with Ctrl.
- **Multiplayer.** One player hosts with `net_host` and the others join with `net_join`; they send values with `net_send` and the engine calls `_peer_joined`, `_peer_left` and `_net_message`. It runs over TCP without encryption: meant for networks you trust.
- **Lists that take several.** `ItemList` honours `select_mode`: with `Ctrl` and `Shift`, or switching a row with every click, and calls `_multi_selected`.
- **Tone curves.** `WorldEnvironment` offers Reinhard, filmic and ACES, so strong lights do not burn out.
- **Icons in lists and trees.** Each row can carry a picture (`item_<n>/icon`).
- A new icon, drawn by Nodalia. Preferences lets you switch to two other drawings.
- **Classes in scripts.** `class` with fields, methods, `init` and `extends`, to give shape to enemies, items or inventories.
- **Panels your way.** The View menu hides or shows the scene dock and the inspector, swaps their sides or leaves only the view (Ctrl+1, Ctrl+2, Ctrl+Shift+F). The editor remembers it.
- **Sound effects.** A script puts filters (low pass and high pass), echo or reverb on a bus with `set_bus_effect`, or on everything with `Master`.
- **Smooth curves.** Paths (`Path2D`, `Path3D`) and lines (`Line2D`) can bend through their points with **Smooth curve**.
- **Cross-fade between animations.** When a model's animation changes, the new one can take over gradually (**Cross-fade**).
- **Games in several languages.** The project names a CSV of translations (Project settings, Translations) and scripts ask for each text with `tr`, change language with `set_locale` and read it with `locale`.
- **Picture progress bars.** `TextureProgressBar` fills its picture from a side, from the middle or round a centre (for health bars and cooldown dials), with an under and an over picture and tints.
- **Formatted text.** `RichTextLabel` reads BBCode (`[b]`, `[u]`, `[s]`, `[color]`, `[center]`, `[right]`, `[br]`), wraps its lines and can be typed out letter by letter.
- **Animated sprites in 3D.** `AnimatedSprite3D` plays its runs of pictures in space. The pictures only the frames of a run name are now loaded in the editor and in exported games too (they drew nothing before).
- **Speed at a glance.** View, Performance shows frames per second, frame and game step times and the node count while the game plays.
- **Scroll bars.** `HScrollBar` and `VScrollBar` of their own drag, page and report `_value_changed`.
- **Panoramic skies.** A `WorldEnvironment` can draw an equirectangular picture as its sky (**Panorama**), also when a project is imported.
- **Markers and listeners.** New `Marker2D`, `Marker3D`, `AudioListener2D` and `AudioListener3D` nodes; a listener marked **Hears here** hears in place of the camera.
- **Dialogs.** `AcceptDialog` and `ConfirmationDialog` show a title, a message and buttons; while one shows only it answers, reporting `_confirmed` and `_canceled` (Enter accepts, Escape cancels).
Tile maps draw the mirrored and turned tiles of imported projects.
`ParallaxBackground` honours its scroll limits.
`RichTextLabel` draws `[i]` as slanted letters.
A `CanvasLayer` can be turned and sized, not only moved.
The pictures on built-in 3D shapes can be tiled and moved.
A `SubViewportContainer` shows its `SubViewport` through its own camera, for a minimap or a second view.
Translations are also read from gettext `.po` files, one for each language.
Project settings have audio buses, each with the volume it starts at.
View, Performance shows a graph of the last frames and the scripts that take longest.
Scripts can go through the children of a node with `children`.
`CodeEdit` works: line numbers, indenting with Tab and automatic indentation on Enter.
Scripts can turn a 2D or 3D node to face a point with `look_at`, and go between two angles the short way with `lerp_angle`.
**Plurals in translations.** `tr_n(key, count)` picks the form each language asks for.
**Curves and ramps at a glance.** The size over a particle's life is edited by dragging points on a graph, and its colours show as a strip.
**`ColorPicker` in the scene.** The colour panel can sit in the interface, not only open from a button.
**On-screen joystick.** `VirtualJoystick` holds four actions as strongly as it is pushed.
**Things held by a bone.** `BoneAttachment3D` follows the `bone_name` bone of its parent's model, animation included.
**Script texts.** `format`, `pad_zeros` and `repeat`.
**More script maths.** `move_toward`, `snapped`, `wrap`, `smoothstep`, `exp`, `log`, arc functions and degree/radian conversion.
**3D block maps.** `GridMap` places a shape in the cells of a grid and can be stood on; its cell list and instance lists are edited in the inspector.
**Shared classes.** Classes declared in the autoloads' scripts can be used from every script.
**Fuller web requests.** `request` takes a method (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`) and your own headers.
**Texts translate themselves.** A control text (label, button, menu, tab, dialog…) that is a key of the translations shows its translation in the game (`auto_translate_mode` turns it off).
**Remote calls.** `net_call` runs a node's `rpc_…` function on another player; no other function can be called from outside.
**Events in scripts.** `_input(event)` is handed every key, button, pointer move and pad axis.
**Links.** `LinkButton` opens its web `uri` in the browser, and the links in the editor's About window now open.
**Sounds held while paused.** Pausing the game (or `process_mode`) holds sounds already playing, and they go on from where they were.
**Network spawning.** A `MultiplayerSpawner` makes and removes on the guests the scenes in `spawnable_scenes` that the host spawns under `spawn_path`.
**Network synchronisation.** A `MultiplayerSynchronizer` keeps the properties named in `properties` on every guest as the host has them.
**Parallax backgrounds.** `ParallaxBackground` and `ParallaxLayer` move each layer at its own pace with the camera and repeat it with `motion_mirroring`.
**Repeated meshes.** `MultiMeshInstance3D` draws one mesh at every place in `instances`, sharing its triangles, and `MultiMeshInstance2D` does the same with a picture.
**Popups.** `PopupPanel` shows over the game and goes when pressed outside or with Escape, reporting `popup_hide`.
**On-screen notices in 3D.** `VisibleOnScreenNotifier3D` and `VisibleOnScreenEnabler3D` know whether the camera sees their box.
**TabBar and LinkButton.** `TabBar` is drawn and changes tab by mouse and keyboard; `LinkButton` looks like a link.
**Colour picker.** `ColorPickerButton` opens a panel of saturation and value, hue and opacity, and reports `color_changed`.
**Menu bar.** `MenuBar` shows the `PopupMenu`s inside it side by side, with mouse and keyboard.
**MP3 sound.** Games play MP3 files besides WAV and Ogg. Building Orbe now needs Rust 1.89 or later.
**WebP pictures.** Textures can be WebP, lossy or lossless.
**Web requests.** Scripts ask a server through an `HTTPRequest` node (for leaderboards or online content) and read JSON with `parse_json`.
**2D skeletons.** `Polygon2D` skins follow the `Bone2D`s of a `Skeleton2D` by their weights, to animate characters without seams.
**ReferenceRect.** A guide frame shown in the editor (and in the game with `editor_only` off).
**VisibleOnScreenEnabler2D.** Stops a node while it is off screen and wakes it when seen, so far enemies cost nothing.
**Foldable container (FoldableContainer).** A titled panel that folds with a click or Enter and hides what it holds.
**Line wrapping in TextEdit.** With `wrap_mode` long lines break at spaces, and the caret, mouse and arrows follow the rows on screen.
**Touch buttons.** `TouchScreenButton` puts a button on the screen that holds an input action while touched, with `_pressed` and `_released` and a pressed picture.
**Pause.** Scripts hold and resume the game with `pause(true)` and ask with `paused()`. Each node's `process_mode` says what it does then (inherit, stop, move only while paused, always or never), so a pause menu keeps answering.
