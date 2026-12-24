## Español

### Novedades

- **30 idiomas en el nuevo editor.** El editor en Rust habla los idiomas de toda la suite y sigue el idioma del sistema (o `ORBE_LANG`). Son traducciones automáticas sin revisión de hablantes nativos.
- **Luces 2D con sombras e imágenes SVG.** Las luces iluminan la escena, los `LightOccluder2D` proyectan sombras, y los dibujos SVG se usan como cualquier imagen.
- **Sonido y partículas en 3D.** `AudioStreamPlayer3D` se oye desde la cámara y `CPUParticles3D` llena las escenas de partículas iluminadas.
- **Más nodos que funcionan.** `Sprite3D` y `Label3D` ponen imágenes y texto en el mundo, `SpringArm3D` acerca la cámara al chocar, `RemoteTransform` mueve otro nodo y los sprites animados guardan varias animaciones con nombre. `Path3D` mueve cosas por un recorrido, las imágenes y textos 3D pueden mirar a la cámara, las áreas detectan tiles sólidos y los materiales pueden brillar con luz propia. Un `WorldEnvironment` pone cielo, luz ambiente, niebla, exposición y resplandor a las escenas 3D. Los modelos glTF muestran sus mapas de relieve, rugosidad, metal y brillo, y el cubo, la esfera y las demás formas propias admiten una imagen y un relieve. Una malla o un modelo entero se hace sólido con un botón. Los guiones guardan y cargan datos de la partida y tienen las llamadas habituales sobre textos y listas. Los mandos funcionan en Linux. `GPUParticles2D` y `GPUParticles3D` también emiten, incluso en escenas importadas. El editor de guiones muestra qué recibe cada función mientras la escribes. Las transiciones pueden pasarse, rebotar y vibrar como un muelle (`back_out`, `bounce_out`, `elastic_out`). En la vista 2D puedes elegir varios nodos con un recuadro, moverlos juntos y ver la cuadrícula al ajustar con Ctrl.
- Icono nuevo, dibujado por Nodalia. En Preferencias puedes cambiarlo por otros dos dibujos.

## English

### What's new

- **30 languages in the new editor.** The Rust editor speaks every language of the suite and follows the system language (or `ORBE_LANG`). The translations are automated drafts without native review.
- **2D lights with shadows, and SVG pictures.** Lights shine on the scene, `LightOccluder2D` nodes cast shadows, and SVG drawings work like any picture.
- **Sound and particles in 3D.** `AudioStreamPlayer3D` is heard from the camera, and `CPUParticles3D` fills scenes with lit particles.
- **More nodes that work.** `Sprite3D` and `Label3D` put pictures and text in the world, `SpringArm3D` pulls the camera in at walls, `RemoteTransform` moves another node, and animated sprites keep several named animations. `Path3D` moves things along a route, 3D pictures and text can face the camera, areas see solid tiles and materials can glow. A `WorldEnvironment` gives 3D scenes a sky, ambient light, fog, exposure and bloom. glTF models show their normal, roughness, metal and glow maps, and the built-in shapes take a picture and a relief map. A mesh or a whole model becomes solid ground with one button. Scripts save and load game data, and have the usual calls on texts and lists. Gamepads work on Linux. `GPUParticles2D` and `GPUParticles3D` emit too, also in imported scenes. The script editor shows what each function takes while you write it. Tweens can overshoot, bounce and spring (`back_out`, `bounce_out`, `elastic_out`). In the 2D view you can pick several nodes with a box, move them together and see the grid while snapping with Ctrl.
- A new icon, drawn by Nodalia. Preferences lets you switch to two other drawings.
