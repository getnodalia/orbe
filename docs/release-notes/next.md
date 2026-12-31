Novedades para la próxima versión de Orbe.

*News for the next Orbe release.*

## Español

### Novedades

- **Personajes que mezclan animaciones.** Un modelo pasa de andar a correr poco a poco, con los pasos a la vez, y puede saludar o disparar con un brazo mientras camina, o respirar e inclinarse sin dejar de correr. Se elige en el inspector, hueso incluido, y se ve moverse en la vista al seleccionarlo. Un estado puede repartir varias animaciones en un mapa (adelante, atrás y a los lados): se colocan arrastrando y el personaje las combina según hacia dónde se mueve.
- **Tiradores en la vista 3D.** Las formas, los cuerpos, las mallas, las luces, los rayos y los puntos de un camino se ajustan arrastrando en la propia escena. En 2D, varios nodos elegidos se giran y se estiran juntos.
- **Personajes que avanzan con sus propios pasos.** Elige el hueso que lleva al modelo y recorrerá el mismo suelo que su animación, sin que los pies patinen; un cuerpo con guion también puede seguir ese paso.
- **Estados de animación.** Un personaje pasa solo de quieto a andar, correr o saltar según lo que hace, sin guion. Se dibujan en el editor como cajas unidas por flechas, cada una con sus condiciones, y al jugar se ve en cuál está. Los estados se juntan en grupos: una flecha desde «en el suelo» vale para andar, correr y estar quieto.
- **Animaciones de otros personajes.** En Animación ▸ También de, un modelo toma las animaciones de otro archivo, aunque se hicieran para otro esqueleto: otra altura, otras proporciones o huesos con otros nombres. Va bien con las bibliotecas que traen una animación por archivo.
- **Varios objetos a la vez.** Elige varios con Ctrl+clic o con un recuadro (en 3D, Ctrl+arrastrar) y muévelos, gíralos o estíralos juntos en 3D; lo que cambias en el inspector llega a todos, y cada uno conserva lo que no tocas. La tecla F lleva la vista 3D a lo elegido.
- **Juegos para otros sistemas.** «Juego ▸ Exportar juego» saca tu juego para Linux, macOS y Windows desde cualquiera de los tres. La primera vez que eliges otro sistema, Orbe descarga lo que necesita y comprueba que es lo publicado.
- **Partículas que nacen de otras.** Un cohete que estalla y tiñe su estallido, una gota que salpica al caer o una estela de humo: se elige «Nace de» en el emisor y listo. Y con el aire revuelto las partículas se arremolinan.
- **Partículas con la forma de tus modelos.** Un personaje que se deshace en polvo o un logotipo que cae en gotas de su color: en «Nacen en» eliges «La forma de un nodo». En 2D, además, rebotan en el suelo, las paredes y las casillas, o desaparecen al tocarlos.
- **Suelta archivos en la escena.** Arrastra una escena, un modelo, una imagen o un sonido desde Archivos hasta la vista y aparece justo ahí, en 2D y en 3D. En 3D queda de pie sobre el suelo o sobre lo que tenga debajo.
- **Más objetos y pilas que no se caen.** Lo que se queda quieto se duerme y casi no cuesta: mil cajas en reposo van unas 6 veces más rápido en 2D y 18 en 3D, y despiertan en cuanto algo las toca. En 2D, una torre de 20 cajas se sostiene; antes se caía con 5. Dos balas ya no se atraviesan por ir deprisa, y un objeto puede llevar el peso donde tú digas, como un tentetieso.
- **Encuentra el fallo de un guion paso a paso.** Si un guion falla, o llega a una línea que has marcado, el juego se para y enseña el código en esa línea, qué funciones estaban en marcha y cuánto valía todo. Se avanza y se retrocede línea a línea (F10, F11), se vigilan expresiones y el ratón sobre un nombre dice su valor. Con el botón derecho, una marca espera a que se cumpla algo, como `vida < 10`. Tus marcas siguen ahí cuando vuelves a abrir la escena.
- **Imágenes, sonidos y modelos a un clic.** En el inspector ya no se escriben rutas: el campo enseña la imagen, abre los archivos del proyecto con un buscador y acepta los que arrastres desde Archivos. Los sonidos se escuchan ahí mismo, y un archivo que falta sale en rojo.
- **Cada juego con su icono.** Elige una imagen en «Ajustes del proyecto» y será la cara del juego en su ventana, en el programa de Windows, en la app de Mac y en la pestaña del navegador.
- **Juegos en la web.** En la misma ventana, «Web» guarda el juego entero en una sola página `.html`, que se abre con un doble clic o se sube a cualquier sitio; ocupa unos 4 MB más lo que pese el juego. Funcionan el teclado, el ratón, el sonido y las partidas guardadas; el multijugador, no. Se ha probado solo en Chromium.
- **Más formas 3D.** Conos, anillos y prismas, junto a los cubos, esferas y cilindros.
- **Menús y marcadores sobre los juegos 3D.** Los textos, botones y barras se dibujan encima de la escena, al jugar y en el juego exportado, y se colocan en el editor con el botón «Interfaz» de la vista.
- **Textos con mejor letra.** Los textos sin fuente propia se dibujan suaves, con Nodalia Arco; con `font = "pixel"` vuelven a la letra de píxeles.
- **Juegos nítidos en pantallas de alta resolución.** Con tarjeta gráfica, un juego usa todos los píxeles de la pantalla, también en ventanas grandes, sin cambiar lo que se ve ni dónde.
- **Reflejos de la escena.** Los suelos pulidos, el metal y el agua reflejan lo que se ve en la imagen (se activa en `WorldEnvironment`).
- **Reflejos y luz de toda la sala.** Un nodo `ReflectionProbe` mira a su alrededor: el metal refleja también lo que queda fuera de la imagen, y una pared roja tiñe de rojo lo que tiene cerca. Su caja se ajusta arrastrando en la vista.
- **Luces que proyectan una imagen.** Un foco o una bombilla lanza la imagen que elijas en «Proyecta»: una vidriera, una linterna o la sombra de una reja.
- **Telas y gelatinas.** Un nodo `SoftBody3D` cede como lo que es: una bandera que ondea con el viento, un mantel que cae sobre una mesa, una pelota blanda o una cama elástica que devuelve lo que le cae. Se elige por dónde se sujeta, cuánto se dobla y cuánta presión tiene.
- **Coches listos para conducir.** En un `VehicleBody3D`, «Añadir ruedas» pone cuatro a su medida, y su primer guion ya lo conduce con las flechas o WASD. Las ruedas giran con el suelo, patinan si aceleras de más y se bloquean al frenar, y el guion puede saberlo para poner humo o un chirrido.
- **Pies en el suelo y manos que alcanzan.** Con «Pies en el suelo», un personaje pisa bien escaleras y cuestas sin tocar su animación. Un nodo `TwoBoneIK3D` lleva una mano a un objeto y un `LookAtModifier3D` hace que la cabeza lo mire.
- **Pelo, colas y capas que se mueven solos.** Un nodo `SpringBoneSimulator3D` deja que una coleta se quede atrás, se balancee y vuelva a su sitio, sin atravesar la espalda. Se ve en el editor al elegir el personaje.
- **Mandos que vibran.** Un golpe, un motor o un disparo se sienten en las manos: un guion lo pide con `vibrate(fuerte, suave, segundos)`, a todos los mandos o a uno. En Linux, Windows y el navegador; en macOS aún no.
- **Curvas con tiradores.** El tamaño, el giro y el frenado de las partículas a lo largo de su vida siguen curvas suaves: se doblan con dos tiradores, o se empieza por una hecha, como «Crece y se apaga», con el botón secundario.
- **Curvas de movimiento.** El editor de animaciones enseña cómo cambia cada número con el tiempo: arrastra los puntos para mover un fotograma y los tiradores para que arranque, frene o rebote a tu gusto. Se abre con «Curvas».
- **Humo y agua sin cortes.** Con «Contacto suave», las partículas y las superficies transparentes se desvanecen donde tocan el suelo o un objeto.
- **Lluvia que choca de verdad.** Las partículas 3D rebotan, resbalan o desaparecen en los cuerpos fijos, los terrenos, las cuadrículas y las formas recortadas de la escena, también mientras editas. Se elige en «Colisión», en el emisor.
- **Partículas en movimiento al editar.** La vista muestra las partículas vivas, en 2D y 3D, mientras cambias sus ajustes; se pausan y se vuelven a empezar con dos botones.
- **Cuadrículas 3D que se pintan.** Un `GridMap` tiene varias piezas (cubos, formas o modelos) y se pinta en la vista con pincel, rectángulo y relleno, piso a piso; las piezas se giran, tienen choques y un guion puede ponerlas y quitarlas mientras se juega.
- **3D más rápido sin tarjeta gráfica.** El dibujo por procesador usa todos sus núcleos: unas 3 veces más rápido con 4.

## English

### What's new

- **Characters that mix animations.** A model goes from a walk to a run little by little, its steps in time, and can wave or shoot with one arm while it walks, or breathe and lean without breaking its run. It is picked in the inspector, bone included, and seen moving in the view when selected. A state can lay several animations out on a map (ahead, back and to the sides): they are placed by dragging and the character combines them by where it is heading.
- **Grips in the 3D view.** Shapes, bodies, meshes, lights, rays and the points of a path are adjusted by dragging in the scene itself. In 2D, several picked nodes turn and stretch together.
- **Characters that walk with their own steps.** Pick the bone that carries a model and it covers the ground its animation does, so its feet do not slide; a body with a script can take that pace too.
- **Animation states.** A character goes from standing to walking, running or jumping by what it does, with no script. They are drawn in the editor as boxes joined by arrows, each with its conditions, and the current one is lit while playing. States go in groups: one arrow from "on the ground" does for walking, running and standing.
- **Animations from other characters.** Under Animation ▸ Also from, a model takes the animations of another file, even one made for a different skeleton: another height, other proportions or bones with other names. Handy with animation libraries that come one per file.
- **Several objects at once.** Pick several with Ctrl+click or a box (Ctrl+drag in 3D) and move, turn or stretch them together in 3D; what you change in the inspector reaches all of them, and each keeps what you did not touch. The F key brings the 3D view to what is picked.
- **Games for other systems.** Game ▸ Export game makes your game for Linux, macOS and Windows from any of the three. The first time you pick another system, Orbe downloads what it needs and checks that it is what was published.
- **Particles born from others.** A rocket that bursts in its own colour, a drop that splashes, a trail of smoke: pick "Born from" on the emitter. Turbulence makes particles swirl.
- **Particles in the shape of your models.** A character that turns to dust or a logo that falls in drops of its colours: pick "A node's shape" under "Born in". In 2D they also bounce off the ground, walls and tiles, or vanish on them.
- **Drop files into the scene.** Drag a scene, a model, a picture or a sound from Files onto the view and it lands right there, in 2D and in 3D. In 3D it stands on the ground or on whatever is under it.
- **More objects, and piles that stand.** What lies still falls asleep and costs almost nothing: a thousand boxes at rest run about 6 times as fast in 2D and 18 in 3D, and wake when something touches them. In 2D a tower of 20 boxes stands; it used to fall with 5. Two bullets no longer pass through each other, and an object can carry its weight where you say, like a roly-poly toy.
- **Track down what is wrong in a script, step by step.** When a script fails, or reaches a line you marked, the game stops and shows the code at that line, the functions under way and what everything was worth. Go forward and back line by line (F10, F11), watch expressions, and rest the pointer on a name to read its value. With the secondary button, a mark waits for something to hold, such as `life < 10`. Your marks are still there when you open the scene again.
- **Images, sounds and models a click away.** No more paths typed in the inspector: the field shows the picture, opens the project's files with a search and takes what you drag from Files. Sounds are heard right there, and a missing file shows in red.
- **An icon for each game.** Pick an image in Project settings and it is the game's face in its window, in the Windows program, in the Mac app and in the browser's tab.
- **Games on the web.** In the same window, Web saves the whole game as a single `.html` page, which opens with a double click or goes on any site; it takes about 4 MB and the game's own size. Keyboard, mouse, sound and saves work; multiplayer does not. It has been checked in Chromium only.
- **More 3D shapes.** Cones, rings and prisms, next to cubes, spheres and cylinders.
- **Menus and scores over 3D games.** Texts, buttons and bars are drawn over the scene, while playing and in the exported game, and are laid out in the editor with the view's Interface button.
- **Better letters.** Texts with no font of their own are drawn smooth, in Nodalia Arco; `font = "pixel"` brings back the pixel letters.
- **Sharp games on high-resolution screens.** With a graphics card, a game uses every pixel of the screen, in large windows too, without changing what is seen or where.
- **Reflections of the scene.** Polished floors, metal and water mirror what the picture shows (turned on in `WorldEnvironment`).
- **Reflections and light of the whole room.** A `ReflectionProbe` node looks around itself: metal also reflects what is out of the picture, and a red wall tints what stands by it. Its box is fitted by dragging in the view.
- **Lights that throw a picture.** A spotlight or a bulb throws the image chosen in “Projects”: a stained glass window, a torch or the shadow of a grille.
- **Cloth and jelly.** A `SoftBody3D` node gives way as the real thing does: a flag in the wind, a tablecloth that falls over a table, a soft ball or a trampoline that throws back what lands on it. You choose what holds it, how it folds and how full it is.
- **Cars ready to drive.** On a `VehicleBody3D`, Add wheels puts four made to its size, and its first script already drives it with the arrows or WASD. Wheels roll with the ground, spin when you push too hard and lock when you brake, and a script can tell, to add smoke or a screech.
- **Feet on the ground and hands that reach.** With Feet on the ground, a character steps right on stairs and slopes with its animation untouched. A `TwoBoneIK3D` node takes a hand to an object and a `LookAtModifier3D` makes the head look at it.
- **Hair, tails and capes that move by themselves.** A `SpringBoneSimulator3D` node lets a ponytail lag behind, sway and come back, without going through the back. It shows in the editor when the character is picked.
- **Gamepads that vibrate.** A blow, an engine or a shot is felt in the hands: a script asks for it with `vibrate(strong, weak, seconds)`, on every pad or on one. On Linux, Windows and in the browser; not yet on macOS.
- **Curves with handles.** The size, the spin and the braking of particles over their life follow smooth curves: two handles bend them, or the secondary button starts from a ready one, such as "Swells and fades".
- **Motion curves.** The animation editor shows how each number changes over time: drag the points to move a key and the handles to make it start, brake or bounce as you like. It opens with Curves.
- **Smoke and water without hard cuts.** With Soft contact, particles and see-through surfaces fade where they touch the ground or an object.
- **Rain that really lands.** 3D particles bounce, slide or vanish on the still bodies, terrains, grids and cut shapes of the scene, while you edit too. Pick it under Collision, on the emitter.
- **Particles move while you edit.** The view shows them alive, in 2D and 3D, as you change their settings; two buttons pause them and start them again.
- **3D grids you can paint.** A `GridMap` holds several pieces (cubes, shapes or models) and is painted in the view with a brush, a rectangle and a fill, floor by floor; pieces turn, are solid, and a script can place and remove them during the game.
- **Faster 3D with no graphics card.** Drawing on the processor uses all its cores: about 3 times as fast with 4.
