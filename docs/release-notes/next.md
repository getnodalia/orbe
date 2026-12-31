Orbe pasa a su motor y editor propios, escritos en Rust.

*Orbe moves to its own engine and editor, written in Rust.*

## Español

### Novedades

- **Archivos `.orb`.** Las escenas se guardan como `.orb` y el proyecto como `project.orb`; los `.orbe` y `project.orbe` se siguen abriendo.
- **Motor y editor nuevos, propios y en Rust.** Escenas, renderizado 2D y 3D, físicas, audio, animación, navegación, interfaz y un lenguaje de scripts propio.
- **Modelos glTF.** Importa modelos de Relieve y de otras herramientas, y los recarga cuando cambian.
- **Personajes que mezclan animaciones.** Un modelo pasa de andar a correr poco a poco, con los pasos a la vez, y puede saludar o disparar con un brazo mientras camina. Se elige en el inspector, hueso incluido, y se ve moverse en la vista al seleccionarlo.
- **Personajes que avanzan con sus propios pasos.** Elige el hueso que lleva al modelo y recorrerá el mismo suelo que su animación, sin que los pies patinen; un cuerpo con guion también puede seguir ese paso.
- **Estados de animación.** Un personaje pasa solo de quieto a andar, correr o saltar según lo que hace, sin guion. Se dibujan en el editor como cajas unidas por flechas, cada una con sus condiciones, y al jugar se ve en cuál está.
- **Varios objetos a la vez.** Elige varios con Ctrl+clic o con un recuadro (en 3D, Ctrl+arrastrar) y muévelos, gíralos o estíralos juntos en 3D; lo que cambias en el inspector llega a todos, y cada uno conserva lo que no tocas. La tecla F lleva la vista 3D a lo elegido.
- **Juegos en la web.** «Juego ▸ Exportar para la web» guarda el juego entero en una sola página `.html`, que se abre con un doble clic o se sube a cualquier sitio; ocupa unos 4 MB más lo que pese el juego. Funcionan el teclado, el ratón, el sonido y las partidas guardadas.
- **Mejor luz en 3D.** Sombras suaves y nítidas también en escenas grandes, reflejos y luz del cielo, y sombra de contacto en los rincones (se activa en `WorldEnvironment`).
- **Transparencia en 3D.** Cristal, humo y fuego: las superficies se mezclan con lo que hay detrás, se recortan o suman luz, y los bordes de los sprites son suaves.
- **Más formas 3D.** Conos, anillos y prismas, junto a los cubos, esferas y cilindros.
- **Menús y marcadores sobre los juegos 3D.** Los textos, botones y barras se dibujan encima de la escena, al jugar y en el juego exportado, y se colocan en el editor con el botón «Interfaz» de la vista.
- **Textos con mejor letra.** Los textos sin fuente propia se dibujan suaves, con Nodalia Arco; con `font = "pixel"` vuelven a la letra de píxeles.
- **Juegos nítidos en pantallas de alta resolución.** Con tarjeta gráfica, un juego usa todos los píxeles de la pantalla, también en ventanas grandes, sin cambiar lo que se ve ni dónde.
- **Reflejos de la escena.** Los suelos pulidos, el metal y el agua reflejan lo que se ve en la imagen (se activa en `WorldEnvironment`).
- **Humo y agua sin cortes.** Con «Contacto suave», las partículas y las superficies transparentes se desvanecen donde tocan el suelo o un objeto.
- **Partículas nuevas.** El humo y el polvo se quedan atrás cuando su emisor se mueve, dejan estela, rebotan en el suelo, siguen a los atractores y cambian a lo largo de su vida con curvas. En 3D pueden mostrar una imagen o los fotogramas de una hoja.
- **Partículas en movimiento al editar.** La vista muestra las partículas vivas, en 2D y 3D, mientras cambias sus ajustes; se pausan y se vuelven a empezar con dos botones.
- **Cuadrículas 3D que se pintan.** Un `GridMap` tiene varias piezas (cubos, formas o modelos) y se pinta en la vista con pincel, rectángulo y relleno, piso a piso; las piezas se giran, tienen choques y un guion puede ponerlas y quitarlas mientras se juega.
- **Multitudes en 3D.** Miles de objetos, sprites o partículas iguales comparten una sola forma y se dibujan juntos.
- **Dibujo directo a la pantalla.** Con tarjeta gráfica, cada imagen va de la tarjeta a la ventana sin copiarse por el camino, en el editor y en los juegos exportados.
- **El editor abre una escena 3D desde su propia cámara**, así empiezas con la vista que elegiste.
- **3D más rápido sin tarjeta gráfica.** El dibujo por procesador usa todos sus núcleos: unas 3 veces más rápido con 4.
- **Juegos 2D en la tarjeta gráfica.** Un juego 2D exportado se dibuja con ella, también con luces y sombras.
- **Enlaces en los textos.** `[url]` en un `RichTextLabel` se subraya y, al pulsarlo, llama a `_meta_clicked(meta)` en su guion.
- **Iconos en los botones.** Un botón muestra su `icon` junto al texto y `expand_icon` lo ajusta a su altura.

### Notas

- **No es compatible con los proyectos de Orbe 0.6 tal cual.** Las escenas `.tscn`, `.scn`, `.tres` y `.res` se importan, pero no se ejecutan sus scripts GDScript ni C#, ni sus shaders. Guarda una copia y quédate en 0.6 si tu proyecto depende de ellos.
- Exporta para la web y para el sistema en el que se ejecuta el editor, no para Android ni iOS. La página web solo se ha probado en Chromium, y en ella no funciona el multijugador.
- El renderizado es mucho más sencillo, los mandos no vibran y no hay FBX.
- En Windows ya no se instala `orbe.console.exe`, y las asociaciones son `.orb`, `.orbe`, `.scn` y `.tscn`.

## English

### New

- **`.orb` files.** Scenes save as `.orb` and the project as `project.orb`; `.orbe` files and `project.orbe` still open.
- **A new engine and editor, Orbe's own, in Rust.** Scenes, 2D and 3D rendering, physics, audio, animation, navigation, interface and a scripting language of its own.
- **glTF models.** Models from Relieve and other tools are imported and reloaded when they change.
- **Characters that mix animations.** A model goes from a walk to a run little by little, its steps in time, and can wave or shoot with one arm while it walks. It is picked in the inspector, bone included, and seen moving in the view when selected.
- **Characters that walk with their own steps.** Pick the bone that carries a model and it covers the ground its animation does, so its feet do not slide; a body with a script can take that pace too.
- **Animation states.** A character goes from standing to walking, running or jumping by what it does, with no script. They are drawn in the editor as boxes joined by arrows, each with its conditions, and the current one is lit while playing.
- **Several objects at once.** Pick several with Ctrl+click or a box (Ctrl+drag in 3D) and move, turn or stretch them together in 3D; what you change in the inspector reaches all of them, and each keeps what you did not touch. The F key brings the 3D view to what is picked.
- **Games on the web.** Game ▸ Export for the web saves the whole game as a single `.html` page, which opens with a double click or goes on any site; it takes about 4 MB and the game's own size. Keyboard, mouse, sound and saves work.
- **Better light in 3D.** Soft shadows that stay sharp in large scenes, reflections and light from the sky, and contact shadows in corners (turned on in `WorldEnvironment`).
- **See-through surfaces in 3D.** Glass, smoke and fire: surfaces blend with what is behind them, are cut out or add light, and sprites have soft edges.
- **More 3D shapes.** Cones, rings and prisms, next to cubes, spheres and cylinders.
- **Menus and scores over 3D games.** Texts, buttons and bars are drawn over the scene, while playing and in the exported game, and are laid out in the editor with the view's Interface button.
- **Better letters.** Texts with no font of their own are drawn smooth, in Nodalia Arco; `font = "pixel"` brings back the pixel letters.
- **Sharp games on high-resolution screens.** With a graphics card, a game uses every pixel of the screen, in large windows too, without changing what is seen or where.
- **Reflections of the scene.** Polished floors, metal and water mirror what the picture shows (turned on in `WorldEnvironment`).
- **Smoke and water without hard cuts.** With Soft contact, particles and see-through surfaces fade where they touch the ground or an object.
- **New particles.** Smoke and dust stay behind when their emitter moves, leave trails, bounce off the floor, follow attractors and change along their life with curves. In 3D they can show a picture or the frames of a sheet.
- **Particles move while you edit.** The view shows them alive, in 2D and 3D, as you change their settings; two buttons pause them and start them again.
- **3D grids you can paint.** A `GridMap` holds several pieces (cubes, shapes or models) and is painted in the view with a brush, a rectangle and a fill, floor by floor; pieces turn, are solid, and a script can place and remove them during the game.
- **Crowds in 3D.** Thousands of equal objects, sprites or particles share one shape and are drawn together.
- **Drawn straight to the screen.** With a graphics card, each picture goes from the card to the window with no copy on the way, in the editor and in exported games.
- **The editor opens a 3D scene from its own camera**, so you start with the view you chose.
- **Faster 3D with no graphics card.** Drawing on the processor uses all its cores: about 3 times as fast with 4.
- **2D games on the graphics card.** An exported 2D game is drawn with it, lights and shadows included.
- **Links in texts.** `[url]` in a `RichTextLabel` is underlined and a click on it calls `_meta_clicked(meta)` in its script.
- **Icons on buttons.** A button shows its `icon` beside its text, and `expand_icon` fits it to its height.

### Notes

- **Orbe 0.6 projects do not work as they are.** `.tscn`, `.scn`, `.tres` and `.res` scenes are imported, but their GDScript and C# scripts and their shaders do not run. Keep a copy, and stay on 0.6 if your project depends on them.
- Games are exported for the web and for the system the editor runs on, not for Android or iOS. The web page has been checked in Chromium only, and multiplayer does not work in it.
- The renderer is much simpler, gamepads have no vibration and there is no FBX.
- On Windows `orbe.console.exe` is gone, and the file associations are `.orb`, `.orbe`, `.scn` and `.tscn`.
