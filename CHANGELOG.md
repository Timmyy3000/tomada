# Changelog

## Unreleased

- **A note you are still writing** is there again even after all of Tomada, or the whole computer, stopped. Only the last moment before it can be missing.
- **Tomada starts again after it was closed by force.** On Windows a new start could end at once and say nothing while the old one was still on its way out. Now it waits, and says so if that takes longer than ten seconds.
- **A review note stays with its own shot.** When you take a shot out and the same file is in another one, the note no longer goes over to that one.
- **“Edit | Review” stays where it is** when a message appears: messages now stand to the right of it.

## 0.10.1 (2 January 2027)

Review your film: draw and write on the picture, finish the review, and any agent can fix what you marked. Exported MP4s no longer get a loud click at sharp sounds. And your agent can cut to the beat of music.

- **Review your film:** the new switch “Edit | Review” shows it as large as the window allows. Draw on the picture or just type, and the film stops there and goes on with Enter. Each note keeps its moment, its shot and a picture, and goes along when you edit the film. “Finish review” copies what is open for any agent. What it fixes leaves the list by itself and is under “Past reviews”, where you can open it again. The notes lie in a folder beside the film, never in it. See [review notes](docs/review-notes.md). Review works on Tomada projects, not on an MP4 by itself yet, and hasn't been tried by hand on a Mac.
- **No more loud click in an exported MP4.** A sharp sound, such as an "s" or a clap, could come out as a click that was not in the film. The sound of an MP4 now also has 256 kbit/s in place of 192: about half a megabyte more for each minute. Export a film again if you heard such a click in it.
- **No silence at the first “Hear the film”.** Switching to the film's sound while a scene plays no longer stops the sound for a moment: the new sound is made ready first and then takes over. It does the same after an edit during playback that could stop the sound in this way.
- **A project from any folder becomes a scene:** choose “Scene from a project…” and pick it, also on another drive. What it plays is copied into your film's folder, so your film keeps playing when the other folder goes. Tomada says before how much that is, asks about files that lie outside that project's own folder, and after Cancel nothing is left behind.
- **Cutting to music:** your agent can find the beats and the speed of a piece of music, and put cuts, titles and movement on them. It works for steady music with drums. It says in which stretches it isn't sure: there you name the beats, or cut by ear.
- **An edit that moves many moments** says so in one line, not in one for each.

## 0.10.0 (1 January 2027)

Build a long film out of scenes, each with a timeline of its own. Two agents can work in it at once, each in a scene. And in 3D, parts can be see-through and words can lie flat on a table.

- **Letters on a window:** 3D parts can be clear, so that what stands behind them shows: a sign with a soft edge, a glass box, or a model with clear materials. Tomada 0.9.11 and older can't open a film that uses this.
- **A long film can be made of scenes.** Each scene is a timeline of its own, with its clips, sound, captions and graphics, and lies in the film as one clip. Two agents can work in one film at the same time, each in a scene, and undo in a scene leaves the rest as it is. Tomada 0.9.11 and older can't open a film that has scenes; films without them open there as before. See [scenes of a film](docs/film-scenes.md).
- **A film you have becomes a scene of another one:** your agent brings in a whole project of the same size and frame rate, with its clips, sound, captions and graphics. The project itself stays as it is.
- **A part of a film becomes a scene, and a scene becomes a part of the film again.** Your agent names the clips, texts and captions or a group. Every picture and every sound stays as it was; where that can't be, nothing is changed and you hear what is in the way.
- **Hear the film while you work in a scene:** a button beside the loudspeaker plays what the film plays at that place, with its voice and music, in place of the scene's own sound. At the first switch during playback the sound can stop for a moment, up to a fifth of a second.
- **Making room in one step:** your agent can move everything that comes after a point, with captions, titles and sound staying together. What lies across that point, such as music, stays.
- **Large photos in 3D models are made ready too.** A 3D scene with photos of 17 to 38 megapixels in its models was not made ready while the preview stood still, so the first jump to it had to wait for them.
- Cancel an export, and its encoder now gets a moment to end by itself before it is stopped. With **Fast export** that is easier on the graphics card. You can start the next export at once, as before.
- **Words and drawings can lie in a 3D scene,** such as small print on a table. They are seen in perspective as a sheet there would be, go with the camera, and are mirrored from behind. They are drawn over the scene: a part in front of them does not hide them yet. Tomada 0.9.11 and older can't open a film with one. See [texts and drawings at a place in the scene](docs/scenes.md#texts-and-drawings-at-a-place-in-the-scene).

## 0.9.11 (1 January 2027)

Labels stay in place in a 3D scene while the camera moves. Thin lines in your agent's effects can be smooth. And captions with accents, French spaces or long Chinese lines no longer stop a picture from being drawn.

- **A caption with more than 512 characters in a row without a space,** as in Chinese, is broken into lines and drawn. Before, it was taken and then stopped every picture it was in.
- **Captions take the narrow space French has before "!" and "?",** and other special spaces, also when the font has none of its own. A letter whose accent no single font has with it is refused as you write it; before, such a caption was taken and then no picture with it could be drawn.
- **Smooth lines in an effect that draws its own picture:** with `"samples": 4` in its file, thin lines and edges are no longer jagged. Tomada 0.9.10 and older open a film that uses such an effect, but can't draw it.
- **Characters a font lacks are named all at once,** in texts, captions and 3D words, so your agent finds the right font at the first try. A 3D word with such a character is refused now; before, the letter was missing without a word.
- **A graph with only what you want:** the formula in words, the running point and its value can each be left out.
- **Words and drawings at a place in a 3D scene.** Your agent can fix a label to a point of a scene. It then moves and grows with the camera and always faces you, and stays there when the camera move is changed. It is drawn over the scene: a part in front of it does not hide it yet. In the app, Properties says in which scene it is held, and lets go of it. See [texts and drawings at a place in the scene](docs/scenes.md#texts-and-drawings-at-a-place-in-the-scene).

## 0.9.10 (31 December 2026)

Long films with many texts and graphics are quicker to work on. Your agent finds words in a film at once. And in a 3D scene, a picture or video can lie on top of a box, like a page on a table.

- **A page that lies on a table:** in a 3D scene a picture or video can be on any one side of a box, such as its top.
- **Long films with many texts and graphics are quicker to work on.** The preview gets ready what a picture shows, no longer every text, graphic and 3D scene of the whole film each time. Every picture looks as it did.
- **No extra frame at the end any more** when the last sound is a few samples longer than the picture. That frame was mostly black. A film you have that ends so is one frame shorter when you export it again. Sound that goes on for a frame or more still counts.
- **The length of a film:** your agent is told when a film ends before or after the length it was to have, also as it exports it. And it no longer hears that video is missing where a graphic or a 3D scene fills the time.
- **Your agent finds words in a film at once.** Ask it to change a line, and it looks up where that line is, in titles, captions and 3D words, with no need to read the whole film first. In a long film that saves a lot of reading. See [finding words](docs/reference.md#finding-words).
- **A jump to a 3D scene you have not looked at yet shows it sooner.** Once the preview has stood still for a moment, the film's other scenes are made ready too, the nearest first and as many as fit: up to 1 GB, depending on the graphics card.
- **Each change to a long film is taken in more quickly.** In a film of 1,300 texts and graphics the engine has about half as much to do for one.

## 0.9.9 (31 December 2026)

Rain, dust or an endless floor can move with the camera of a 3D scene, and more pictures fit into a scene. On Windows, you can rename a video while its film is open.

- **More pictures fit into a 3D scene.** They take only as much room as they are seen large, so a wall of 41 photographs is no problem any more. One that the camera flies close to stays as sharp as it is.
- A film you put in the place of another is safe when that one crashed in the middle of a save. The crash leaves a file beside the film (`.toma-journal`). Until now that file could turn the new film into the old one, or damage it, without a word. Now Tomada checks whose it is. It mends the film that crashed, as before, and leaves another as it is. Where it can't tell, it changes nothing and says what to do.
- **An effect can follow the camera of a 3D scene.** Rain, dust or an endless floor that your agent writes as an effect then moves with the scene: one camera move moves both. See [the camera of a 3D scene](docs/effect-files.md#the-camera-of-a-3d-scene).
- In a long film the captions on the timeline no longer show a letter and three dots each: a caption shows its words once there is room for them.
- On Windows you can rename, move or delete a video while a film that uses it is open. Until now Windows refused that until you closed the film. For a moment it may still say the file is in use, while Tomada makes a preview of it: try again then. Programs that swap a file for a new one in a single step may still be refused, and so may changes to MP3, WAV, FLAC, AAC and OGG files that are being read.
- When a film is replaced on disk, the marks of what your agent did in the old one no longer stay on the timeline.

## 0.9.8 (31 December 2026)

Your agent can make bigger 3D scenes. Colours of texts and graphics can change over time. With an NVIDIA graphics card, films with footage can export faster. And the preview needs less memory.

- **3D scenes:** soft shadows are smooth now. On a plain floor you could see many faint shadows with an edge each, lying over one another. Every scene with shadows looks a little different for it. A scene that shows mostly soft shadow, such as a large empty floor, takes a little longer to export: about a hundredth of a second more for each 1080p picture on an NVIDIA RTX 3060.
- A project that is open can be replaced on disk, also on Windows. When your agent builds a film anew and puts it in the old one's place, the editor and the small window show the new one by themselves. Until now Windows refused that until you closed them. A change you were just making to the old film isn't made in the new one: Tomada tells you.
- Colours can change over time: your agent can set keys on the colour of a text, and on the fill and the outline of a graphic or one part of it. Between two colours the middle stays clean, so nothing has to fade into a copy of itself any more.
- **Fast export**, if you have an NVIDIA graphics card: switch it on in the Export dialog, or ask your agent for it, and the card makes the video file. On one laptop two films in 1080p took 9 to 17 % less time that way, at about the same quality, and their files were 22 and 37 % smaller. A film made mostly of 3D scenes gains little time. It is for films up to 1080p, off unless you choose it, and offered only where it works on your computer. If the card gives up on the way, Tomada makes the file as usual and tells you. See [a fast export](docs/reference.md#a-fast-export).
- **Thousands of pictures in a 3D scene.** Your agent can put one part of a scene at up to 20,000 places at once, in rows, round a wheel or wherever it likes, each with a colour or a picture of its own. The pictures can change while the wheel turns.
- **Far more fits into a 3D scene.** Balls, words and other shapes made in Tomada are as fine as they are seen, so small ones take little: a crowd of dots or twenty 3D words in one scene are no problem. When a scene gets full, your agent is told how much is left and what to do.
- A 3D scene shows up to 16 videos, not 4. For a larger wall of screens your agent can use one video that holds many.
- A film with large 3D models exports faster where two 3D scenes are seen at the same time. Until now their pictures went to the graphics card again for every frame.
- **A project holds 16 times as much:** 1 GB of pictures, 3D models and drawings, not 64 MB, so that many tries at a scene fit into one film. Your agent is told how much is left. If a project does get full, what was brought in and never used can make room; whatever an undo or another version could still ask for stays.
- Changing words, and other small edits, no longer read the large pictures and models of a project each time.
- **3D scenes:** a camera that goes to look straight down, or over the top of a scene, no longer whirls round or jumps on the way. And `roll` turns its picture, with keys too, for a street seen from above. If you have a film where the camera goes over the top and down on the far side, look at it again: the picture is upside down there now, until you turn it with `roll`. See [straight down, and over the top](docs/scenes.md#straight-down-and-over-the-top).
- **Films with many 3D models take far less memory.** Tomada unpacked the pictures of every scene in the film as soon as it was opened, once for each model that had them. Now it keeps those used last, up to a limit, and gets the next scene ready where it fits. A picture that many models share is there once.
- A text layer can have several lines, with the space between them set and each aligned to the left, the middle or the right. Letters and words that come one by one go on from line to line. See [several lines](docs/editable-type.md#several-lines).
- A new 3D scene or a graph no longer has to lie on top of everything: your agent can put it under the titles as it makes it, and move any layer up or down in one step.
- Your agent can ask how wide a word will be before it places it, so words that stand side by side are spaced right the first time. See [measuring text](docs/editable-type.md#measuring-text).
- A layer can hold a minute of motion capture and more: 131,072 keys instead of 4,096, 16,384 for one property. Your agent can hand them over as a table, a `.csv` in the project's folder. See [keys out of a table](docs/moving-graphics.md#keys-out-of-a-table).
- A film you open again shows a picture at once wherever you go in it, also right after opening and with many large clips. Before, the preview had to rest for a moment first.
- While a video is exported and you open another project, **Export** shows the video's own name and picture and says which project it is from. It used to show the name of the project you had just opened, and there a failed export could look like that project's. And if it fails while **Export** is open again in the first project, **Try again** uses the name and settings you had chosen.
- Projects you have left no longer keep up to eight small helper programs running until Tomada is closed: those for waveforms, sound and pictures end a minute later, or once they are done with their work, and start again when they are needed.
- A text whose colour changes by keyframes says so in **Properties**, with the colours it goes through. Changing its words or its length keeps them.

## 0.9.7 (31 December 2026)

Your agent can export long films at a set loudness again. The start page shows a picture of every project. And importing a file with damaged sound no longer makes Tomada hang.

- A film longer than about a minute and a half can be exported at a set loudness again. Asked by your agent, that export stopped with "The file exists".
- Importing a file with damaged sound no longer makes Tomada hang.
- Ungrouping no longer drops a group's motion blur without a word. Your agent is told to turn it off first.
- Automatic captions no longer join words with a long pause between them.
- A download of the cutout's files that can't be read back starts over, and doesn't go on behind damaged bytes.
- `npx tomada` says why a download couldn't be written, and leaves nothing half done.
- Closing a project while its sound is starting leaves no engine running.
- An export that is done no longer shows as failed when you have another project open.
- The chat goes on when Codex stops just as it is written to.
- The start page shows a picture of every project, also of those you never opened or your agent made. It says when each was last changed and uses the name you gave the film. A project that is empty or can't be opened says so.

## 0.9.6 (29 December 2026)

The chat can now do what your Claude Code or Codex can do: run commands, open web pages and use your own tools. You choose whether it asks first. And your agent can look up styles from real films before it plans one.

- The chat can do what your Claude Code or Codex can do: run commands, open web pages, fetch or make a picture and put it in your film, and use your own MCP servers, skills and instructions. It works freely in your project's folder, and asks before other commands, before it writes elsewhere and before a new website. Or choose **Full access** beside the model, and it never asks, except once about what a project's folder brings along. See [what the chat may do](docs/install.md#what-the-chat-may-do).
- See in the chat which command runs, which page is open, and what came out of each step. Claude Code can also ask you questions with choices. What it leaves running is shown, and you can stop it.
- The chat works with any version of Codex. A new one no longer has to wait until we have checked it.
- If a project's folder brings its own settings for Claude Code or Codex, the chat asks once before it uses them.
- Your agent knows where to look before it plans a new film: styles taken from real films, at [directory.tomada.video](https://directory.tomada.video). And in a new film it goes through every place where one shot becomes the next, and chooses how, without being asked. In a film you already have, it does that only for the cuts it makes itself. It only reads those pages and is told to send nothing about your film; [what the site sees](docs/telemetry.md#what-happens-to-it) is your internet address.

## 0.9.5 (27 December 2026)

Keep several versions of a film side by side, and switch between them beside your project's name. And choose how sharp the preview is while it plays, so that 4K and heavy scenes run more smoothly.

- When you rename a version of a film, the line at the top of the window that names it takes the new name at once.
- The bar at the top no longer runs into itself in a small window. While a film is exported, how far it is and **Cancel** can always be seen and pressed: other words go first, and long names of a film and its version are cut.
- Choose how sharp the preview is while a film plays or you scrub: **Auto**, **Full**, **Half** or **Quarter**, beside the sound under the picture. Auto starts at full and goes lower only where the film is too much for your computer. A paused picture is always sharp, and exports stay as they are.
- A 4K film plays more smoothly in the preview, at full quality too.
- A 3D scene with a video on a surface, such as a screen on a table, exports faster and plays more smoothly, above all at **Half** and **Quarter**.
- How long an export takes is said much more exactly on a computer with a graphics card. A film without a 3D scene took more than twice as long as was said, and one with a scene sometimes little more than half as long.
- On Linux, `npx tomada` offers another build of FFmpeg 9.0.2, by BtbN, all of it under the GPL 3. The one before had parts that are not free and may not be passed on. If you have it, Tomada goes on using it; delete `ffmpeg-9.0.2` in `~/.local/share/tomada/npm` and run `npx tomada setup` to get the new one.
- Keep several versions of a film side by side: the menu beside the project's name shows which one is open, makes a new one, switches and renames. Ask in the chat for "a new version" and it opens. Undo and History are each version's own, and **Use as the main version** takes one over without losing the other. Once you have used one as the main version, Tomada 0.9.4 and older can't open the project any more.
- Your agent can look at another version of your film the way it looks at the film itself: see frames, measure the sound, read the timeline and export it.
- Your agent is told which version you have open in the app, so a change you ask for goes into the one you see.
- A damaged or hostile project file can't make Tomada hang when it is opened. Such a file is refused.
- Installing the desktop app on Windows no longer fails with an unclear error when a virus scanner is looking at the fresh download. Tomada waits a few seconds for the file to be free, then installs it; if it stays held, it says so and tells you where the file is so you can start it yourself.

## 0.9.4 (27 December 2026)

Exports of video are faster with a graphics card: on one computer, a 60-second film took 22 % less time at 1080p and 35 % less at 4K. And your agent can now make Blender shots on a Mac with Apple silicon.

- **Exports of video are faster**, above all of 4K: the graphics card makes the colours of most footage, which FFmpeg did before. The card is first tried out on its own, and FFmpeg goes on doing it where the two are not alike. A long film also exports faster, as frames that don't fit into the cache are no longer packed for it. See [who makes the colours](docs/incremental-rendering.md#who-makes-the-colours).
- The frame cache packs and reads its frames a little faster: an export made again is 3 to 6 % quicker in our measurements. Frames kept by an earlier version are drawn again once.
- Your agent can make 3D shots on a Mac with Apple silicon too, the same as on Windows and Linux. Blender runs shut in, unable to open your files or reach the internet; on a Mac the walls were tried on macOS 15 and 26.
- The desktop app now decides whether a project folder is allowed by where the folder really is, so a link inside your workspace can't lead the engine or the agent to a folder outside it. Thanks to @Chukwuebuka-2003 (#2).
- When you update Tomada while your agent is running, the agent keeps the old engine until you close it and open it again. If it then can't open a project, it now says so, instead of only telling you to update. You'll see this from the next update on; for this one, close your agent and open it again yourself.
- `shot_make` checks that FFmpeg is there before it asks to download Blender. Until now it found out after the whole shot was drawn.

## 0.9.3 (27 December 2026)

Let a title leave on a word, and it stays on that word when you cut. See a long film as a quick draft first, and hear how long an export takes before it begins. And one slow frame no longer ruins a long export.

- Your agent can hand Tomada edits that its own script made as a file, instead of typing them out. Long films go faster.
- Look at a long film sooner: ask your agent for a draft, a smaller file that is ready much earlier where 3D scenes are drawn without a graphics card. See [drafts](docs/reference.md#a-smaller-quicker-draft).
- A frame that takes longer than a minute to draw, on a computer without a graphics card, is always waited for to its end. Until now, when the computer was paused for over a minute in the middle of such a frame, it could come out black, and nothing said so.
- One slow frame no longer ruins a long export. On a computer without a graphics card, an effect such as `grade` over a 3D scene could be switched off for the rest of the render, and every frame after it failed.
- See a [graph from a formula](docs/plots.md) on the timeline for what it is: its curve, point and axes by name, and the numbers along the axes on one line that opens. **Position** says where the graph is.
- Your agent's undo leaves an edit you made yourself alone, unless you say so.
- Hear before a long export how long it takes: your agent is told when one would clearly take over 10 minutes, and asks you first. See [long exports](docs/reference.md#a-long-export).
- Undo takes a key off a moment again when it had none before. Until now the key stayed on it and went along when the moment moved.
- Let a title leave on a word: ask your agent, and its end stays on that word when you cut or replace the take. See [moments](docs/moments.md).
- Your agent is told to make a change you ask for in the film you are looking at, everywhere it shows, and to check the pauses around it.

## 0.9.2 (27 December 2026)

Ask your agent for a graph of a formula, and the curve draws itself. Say "undo that", and it can take back everything it did for your last request. And change the videos and colours of a 3D scene yourself.

- Say "undo that", and your agent can take back everything it did for a request at once, not only its last edit. Redo brings all of it back. If you edited in between, nothing is undone until you choose. An undo that leaves a gap in the picture says where.
- Show a formula as a graph that draws itself: ask your agent. A point runs along the curve with its value beside it, and another formula later leaves the graph where you put it. See [graphs](docs/plots.md).
- Swap the video on a surface of a 3D scene, or the colours of what is in it, by hand in **Properties**.
- A 3D scene with the glowing table takes about a third less time on a computer without a graphics card.

## 0.9.1 (26 December 2026)

Ask your agent for sounds, such as an impact or a whoosh, for a voice through a phone, or for your film on a 3D screen. Drag moments on the timeline, and see in the chat how far a long step is.

- Let your agent make sounds: an impact, a whoosh, a rise or a heartbeat. They can be changed afterwards ("heavier", "half a second later") and stay on the moment they belong to when you cut. See [sounds](docs/sounds.md).
- Let someone be heard through a phone, from behind a wall or in a room. Works on recordings too.
- Let a video play on something in a 3D scene, such as a phone, a screen or a poster: ask your agent which video, from which second and how fast. Its sound stays a clip of its own. See [a video on a surface](docs/scenes.md#a-video-on-a-surface).
- Change the colour of one material of a 3D model, such as the cup but not the coffee in it.
- Drag a moment on the ruler, and what starts on it goes along.
- See in the chat how far a long step is, such as a 3D shot.
- **Settings** is calmer: a line of help stands only where it helps you decide.
- A video in a 3D scene that lies outside the project's folder waits for your yes, as every other file does. An export says which one is missing.
- A font made to keep Tomada busy for hours, in a film from somebody else, is refused at once, in titles, text, captions and 3D words.
- Let sparks bounce on a floor: `sparks` has a `ground`.
- Keep dark metal and glass whole before a green screen, where they mirror it: `green_screen` has a `shade`.

## 0.9.0 (26 December 2026)

Ask your agent for 3D things in your film, characters that move, and captions that follow the voice. Also new: Tomada sends us anonymous usage counts and your agent's problem reports. You can turn off both.

- Your agent can tell us when something in Tomada fails, confuses it or is missing. And Tomada counts how often it is used, without any identifier. Reports are cleaned of names and paths, but are free text. There is a notice before anything is sent, and a switch for each. See [feedback and usage counts](docs/telemetry.md).
- Put 3D things into your film: ask your agent for a turning product, a word with depth or a cup on a table, or give it a `.glb` model. It lies between your footage and titles, and changes with a sentence. See [3D scenes](docs/scenes.md).
- Watch the film while you talk with your agent: ask it to open the film for you, and Tomada shows it in the small window over your chat, without the editor. It follows every edit.
- Let a drawn character walk, wave, blink and speak: ask your agent for one. Its parts have joints and poses. See [figures](docs/figures.md).
- Let captions follow the voice: the spoken word gets a colour or a box, or the words come one by one, anywhere in the picture. Choose it in the captions' style, or ask your agent. See [the spoken word](docs/captions.md#the-spoken-word).
- Put a new take in a clip: ask your agent to replace the file, also with one you made in another program. Trims, effects, movements, level, group and transitions stay, and what hangs on a word finds it in the new take.
- Tie titles, movements and level changes to a word: ask your agent to let them land on it. They stay on it when you cut, or replace the take. See [moments](docs/moments.md).
- Ask your agent for a 3D shot, such as a cup that turns or a logo in space, and place it over your video. Blender draws it on your computer from a script, shut in: it can't open your files or use the internet. Say "make it blue" and it makes the shot again. The first time it asks you before it downloads Blender (200 to 340 MB). It draws on the processor for now, so finished shots take minutes, long or large ones hours. See [3D shots](docs/shots.md).
- Let a clip change its speed on the way: ask your agent to slow down at a moment and speed up again after it. Picture and sound follow smoothly, and the timeline, the preview and Properties show the change. See [speed ramps](docs/speed.md#speed-ramps).
- Put what was filmed before a green or blue screen into another scene, let sparks burst from a point, and give a whole film one look, with shadows, midtones and highlights of their own. Ask your agent: the effects are `green_screen`, `sparks` and `grade`.
- Let graphics add light to what is below them, or darken it. See [blends](docs/moving-graphics.md#how-it-lies-on-what-is-below).
- Let a label, or a whole group with video in it, stick to something that moves in a video. See [following a point](docs/moving-graphics.md#following-a-point).
- An effect file can draw from nothing, as a `generator`. See [effect files](docs/effect-files.md#generators).
- Stopping an export leaves no hidden file beside your films.
- The floating preview no longer shows the picture off its place for a moment.
- The chat's setup says what the last words of the installers mean, and when to close the old window.
- **Export** says where the file really goes, such as **Documents > Tomada > exports**.

## 0.8.1 (26 December 2026)

Later versions come with one press.

- Press **Update** at the top when a newer Tomada is out. On Windows, Tomada downloads it, checks that we made it, installs it and opens again with your project. It waits for an export, your agent or files being added, and asks first if you go on working. On a Mac, and where an update didn't work, your browser downloads the file and Tomada says what to do next. See [updates](docs/updates.md).
- Put an update off for a week with the **x** beside it.
- Find the chat's setup at the top of **Settings > Chat**, also when the chat works already: to add Claude or Codex, or to sign in with another account.
- **Help** at Home says its name.

**You install 0.8.1 itself by hand,** because 0.8.0 and older can't update themselves. The version after it is the first that comes with one press.

## 0.8.0 (26 December 2026)

Tomada helps you get started, and your agent can zoom in on what you point at.

- See what to do first when you open Tomada for the first time: start with your videos, or set up the chat.
- Set up the chat step by step. Tomada notices when Claude Code or Codex is installed and signed in, and says so before your first request if you aren't.
- Find **Help** on Home and in the project's menu: the chat's setup, the keyboard shortcuts and a form to report a problem.
- Ask your agent to zoom in on a point or a part of the picture. The point comes to the middle, or as near as it can without the picture's edge showing.
- Your agent is told when a moving picture leaves black beside it.
- Choose the quality of an exported video: **Draft** for a small file, **Standard**, or **High** for uploading.
- Import MP3, FLAC, AAC, OGG and M4V files.
- Use a newer Codex than Tomada knows. It asks you first, and turns off what it doesn't know in it.
- Go on with a chat after Claude Code or Codex crashed. Your next request starts it again, in the same conversation.
- Claude Code installed with npm starts on Windows.
- Hear no more tick where something was cut out of the sound.
- Pull a clip's end where the **+** for a transition lies over it.
- Files you add yourself no longer count as an agent's change, so **Undo** stays there for them.
- Captions begin a sentence with a capital also after an "um" that was cut out.
- The engine takes no programs or libraries from the folder it is started in. An FFmpeg that is only found through the project's folder has to be named with `TOMADA_FFMPEG` and `TOMADA_FFPROBE`. See [the engine process](docs/engine-process.md).

**Did you run `npx tomada setup` before? Run `npx tomada@latest setup` once more,** in a folder of your own. Your agent then starts Tomada's engine itself. Until now it went through `npx`, and a project's folder from somebody else could run its own program in Tomada's place. See [the npm package](npm/tomada/README.md#run-npx-outside-of-folders-from-others).

## 0.7.1 (25 December 2026)

A security update. If you use Tomada on Windows, please install it before you open films from other people.

- Opening a film that somebody sent you could start a program from the film's folder. Tomada now looks for programs only where they are installed, and takes no settings from a film's folder. Every earlier version is affected.

## 0.7.0 (25 December 2026)

Busy films play much more smoothly, and your agent can caption speech and cut out ums.

- Play films with many clips at once without long stops. The smallest clips play from small copies. Pausing and exporting use your originals.
- Ask your agent for captions of what is said. It works on your computer, after one download of about 0.7 GB.
- Take out ums and long pauses in one step, and bring them back with one undo.
- Watch the film in a small window over your other apps.
- Use SVG logos with gradients, round corners, clip paths and simple masks.
- Add motion blur to clips, text and groups.
- Fade a group as one picture, or put an effect on all of it.
- Let a value jump, and draw round or dashed lines.
- Edit during playback without interrupting the sound. **Play** at the end starts the film again.
- Move a project's folder and Tomada still finds media imported from now on.
- Uninstalling on Windows removes the small copies too.
- Group a stretch from the middle of a clip together with its sound.

**Keep a copy of your project before you edit.** Once you use something new from this version, 0.6.0 may not open the project or draw the new logos. Undoing the edit won't change that.

## 0.6.0 (24 December 2026)

Change a clip's speed or move a whole scene as a group.

- Slow a clip down, speed it up or give it an exact length.
- Play a clip backwards or hold a frame for as long as you choose.
- Choose whether later clips move or stay put.
- Group clips and pictures with sound, captions and titles. Drag one bar to move them together.
- Choose the folder for a new project as you create it.
- Ask your agent to look up how to make an edit in Tomada.
- Ask for a warmer picture and see the difference.
- Cutouts and exports of more than a minute no longer break off in a chat with Claude Code.
- Try Tomada on a Mac with Apple silicon. This is an early test.

**Keep a copy of your project before you edit.** Once you change a clip's speed or put clips in a group, 0.5.0 can't open the project. Undoing the edit won't change that.

Read the [release notes](docs/releases/v0.6.0.md) for how to update and the known limits.

## 0.5.0 (24 December 2026)

A clip and its sound stay together as you edit.

- Move, trim, split or delete either one and the other follows.
- Hold **Alt** and drag an edge to start the sound before the picture.
- Choose colours and outlines for one caption or all of them.
- Ask for a blurred background without a shadow of the person in it.
- Lay a transparent ProRes 4444 or VP9 video over your footage, with its sound, from one file.
- Ask your agent to find loud peaks and show you which clips they come from.
- Ask for YouTube loudness on export, or for music that swells and sinks when you want it to.
- See how much of your processor, memory and graphics card Tomada uses in **Settings > Monitoring**.

**Keep a copy of your project before you edit.** Moving, trimming or splitting a clip with its sound links them, so this affects most projects you edit. Once a project uses linked clips, transparent video, the new cutout settings, volume keyframes or captions with a colour or outline, 0.4.2 can't open it. Undoing the edit won't change that.

Read the [release notes](docs/releases/v0.5.0.md) for how to update and the known limits.

## 0.4.2 (23 December 2026)

The newest Codex works in the Agent panel, and Tomada can tell you when there's a new version.

- Use Codex 0.178, 0.179 or 0.180. Before, only 0.179 worked.
- Codex can no longer search the web from the **Agent** panel. It could before, without asking you.
- Open **Settings > About** to check for updates. Tomada also looks once a day, unless you turn that off.
- Ask a small model for new wording and it no longer leaves part of the old text behind in our tests.

Read the [release notes](docs/releases/v0.4.2.md) for how to update and the known limits.

## 0.4.1 (23 December 2026)

See what your agent changes as it works on your film.

- Edits light up on the timeline. Point at the edit count in chat to see them again.
- Turn on **Follow** to move along the timeline with your agent.
- Playback starts sooner after you open a film.
- Ask for a number that counts up or words that appear on the beat, all in one text layer. Change the numbers in **Properties** and drag each word to its moment on the timeline.
- Drag a clip and see which track its sound will land on. A voice stays with other voices.
- Split or trim a picture clip and its effect keeps going. You can also mask it with a video.
- Photos no longer flash black when you scrub or play with **Live preview** off.

**Keep a copy of your project.** 0.4.0 can't open a project once you add a counting number or timed words, split a picture clip, trim its start or mask it with a video.

Read the [release notes](docs/releases/v0.4.1.md) for how to update and the known limits.

## 0.4.0 (23 December 2026)

Start anywhere in a film and see the text, graphics and effects play straight away.

- The picture follows as you drag the playhead.
- Open **History** to see your edits and your agent's. Go back to any step without losing the ones that came after it.
- Drop a PNG, JPEG or WebP into **Media**. Put it on the timeline as a clip, with its transparency.
- Move, trim, hide, lock or delete a group your agent made. Drag a word inside it even while the group moves.
- Your agent can see a picture in the reply, check several frames on one sheet and see where an edit put each layer.
- Ask for a shape drawn from a path, a glow, a soft shadow or a wipe that reveals the next shot in blocks.
- The log shows when an export started and ended and how long it took.
- Live preview uses more memory. You can turn it off in **Settings > General**.

**Keep a copy of your project.** Once you use the new project features, 0.3.1 can't open it again.

Read the [release notes](docs/releases/v0.4.0.md) for how to update and the known limits.

## 0.3.1 (23 December 2026)

You can point your agent at more of the timeline, and Space plays again after you type.

- While you pick something for your agent, choose a group, a word, a graphic, a caption or a whole row, not only a clip.
- Press the playhead, the timeline or the viewer to leave a text field. Space then plays, and what you typed stays.
- The moving mark is back in the Agent panel while your agent works.
- Models show their maker's icon and a normal name, such as Opus 5.6.
- If your screen flickers or goes black while a film plays, update your graphics driver first. **Play video without the graphics card** in **Settings > General** may help too.
- Tomada keeps a small log on your PC of what the preview and the engine did. It never holds file names or words from your projects.

Read the [release notes](docs/releases/v0.3.1.md) for how to update and the known limits.

## 0.3.0 (23 December 2026)

Tomada has a new look, from the icon on your desktop to the clips on the timeline. Your 0.2.0 projects open as before. While Tomada is in alpha, what we release is called Nightly.

- Home shows your last project large, with the other recent projects underneath.
- Slim track heads leave more room for clips. Use the eye to hide a picture track or the speaker to mute a sound track.
- Open the mixer in the timeline. Each sound track has its level control beside it.
- Point at a sound clip or select it to see its volume line.
- Read headings, lists, tables and code in the Agent panel. Links show where they lead.
- Open Settings in its own window. Connect Claude Code or Codex under **Agent** and find the version under **About**.
- Choose light or dark and a colour theme. If you never chose a theme, Tomada opens in dark Neutral.
- Export shows progress on a small card. When it finishes, you can carry on typing where you were.
- Menus, dialogs and buttons move a little as they open or answer a press. When your agent finishes, what it changed on the timeline glows once. If Windows is set to show fewer animations, movement is off.
- Playing no longer flashes black when a prepared picture takes over.
- On a large project on our test PC, dragging and scrolling sideways take about half as long as before.
- The installer is larger than before, about 157 MB. We chose faster builds over a smaller download.

Read the [release notes](docs/releases/v0.3.0.md) for how to update and the known limits.

## 0.2.0 (22 December 2026)

Text and graphics now have their own rows on the timeline. Ask your agent to make a title, then pick out a single word and edit it by hand.

- Click a word, shape or clip in the picture to select it on the timeline, or the other way round. Open groups to see individual words.
- Move, resize, turn, fade, trim or delete text and graphics. Retype a word or change its colour. Tomada saves what you've typed before it closes.
- Make rows taller or shorter. Hide and lock settings stay with the project and apply to agent edits and exports.
- Ask your agent to animate text and graphics, move words behind a clip or make a film entirely from graphics.
- Ask for effects on clips and text that change over time, or adjust exposure, white balance, contrast and saturation through your agent.
- Ask your agent to show a shot through a moving shape or cut a person out of a video. Cutouts run on your PC. Check fine edges such as hair.
- Your agent can group items to edit them together. The groups shown on the timeline can differ from the agent's.
- The preview shows text, graphics, effects, masks and cutouts. It keeps the last picture on screen while the next one is being prepared.
- Open a project from any folder, including by double-clicking a `.toma` file. Exports go beside it. Cancelling **Open project** leaves your current project open.
- Tomada asks before using files outside the project folder or someone else's effects. It lists network files separately with the computer each would contact.
- HD `.mp4` exports no longer show skin too red in players. Curved shapes no longer leave thin bright lines.
- Demanding scenes export in about half the time on our test PC.
- The Media list handles thousands of files. Tomada draws single frames faster when many clips are on screen.

Films with lots of graphics or effects still don't play smoothly the first time. **Keep a copy of your project before using the new features.** Once you use them, 0.1.2 can't open it again.

Read the [release notes](docs/releases/v0.2.0.md) for how to update and the known limits.

## 0.1.2 (22 December 2026)

Undo no longer takes away work from before you opened the project, and what you undo can be brought back after a new edit.

- Undo and Redo cover what happened since you opened the project, your edits and the agent's. Undo stops where the project was when you opened it, and says so. Before, one press too many could take back an agent's whole edit from before that.
- When Undo takes back something the agent made, or a lot at once, the status says what left and how much, with Redo beside it.
- Muting an empty track, or changing its other settings, no longer ends Redo.
- When a new edit does end Redo, the status and the Edit menu offer **Bring back what you undid**. It also works after you close and reopen the project.
- A change that only the app holds, such as hiding a video track, no longer offers an Undo that would take back something else.

Read the [release notes](docs/releases/v0.1.2.md) for how to update and the known limits.

## 0.1.1 (22 December 2026)

A security update. Please install it if you have 0.1.0-alpha.1.

- Security: opening a project no longer contacts a network server that the project names. Media on a network share, a mapped network drive or a device outside your workspace folder shows as not available, and says why. The engine refuses such paths before it asks the disk about them, unless you allowed a folder there yourself.
- Security: a media file can no longer make the engine read other files or go online. A playlist named as a video, such as an ffconcat, HLS or DASH file, is refused. The engine reads MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG, and MPEG-TS, AVI, AIFF and W64 under one of those names, by what a file holds and not by its name.
- A file Tomada can't read as video or sound now says which kinds it reads.
- Choosing several files on Home puts them all on the timeline, in the order you chose.
- A value typed for a clip is saved on that clip, at the frame where you typed it, wherever the playhead or the selection goes before you press Enter.

Read the [release notes](docs/releases/v0.1.1.md) for how to update and the known limits.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
