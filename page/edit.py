#!/usr/bin/env python3
"""edit.py: makes get-started-0.8.0/index.html out of the 0.7.0 draft. Every place must be found exactly once."""
import re, shutil
from pathlib import Path
here = Path(__file__).parent; draft, new = here / "draft", here / "get-started-0.8.0"
new.mkdir(exist_ok=True); shutil.copytree(draft / "site", new / "site", dirs_exist_ok=True)
for f in ("start.css", "start.js", "make-site.py"): shutil.copy(draft / f, new / f)
h = (draft / "index.html").read_text(encoding="utf-8")
def swap(a, b):
    global h
    if h.count(a) != 1: raise SystemExit(f"{h.count(a)} times instead of once: {a[:110]}")
    h = h.replace(a, b)
W, H = 2560, 1600
import json
size = json.loads((here / "sizes.json").read_text()) if (here / "sizes.json").exists() else {}
def shot(name, alt, w=None, second=False):
    """A picture with its rings, both as pictures.py wrote them down: size and marks in sizes.json."""
    s = size.get(name, {"w": 1000, "h": 600, "rings": []})
    rings = "".join(f'<i class="ring" style="left:{l}%;top:{t}%;width:{rw}%;height:{rh}%"></i>' for l, t, rw, rh in s["rings"])
    return f'<span class="shot{" second" if second else ""}"><img src="img/{name}.webp" width="{s["w"]}" height="{s["h"]}" alt="{alt}" loading="lazy">{rings}</span>'
fig = lambda name, alt, w: f'<figure style="--w:{w}px">{shot(name, alt)}</figure>'
def step(title, body, pic="", cls=""): return f'<li class="step {cls}"><div class="say"><h3>{title}</h3>{body}</div>{f"""<div class="pics">{pic}</div>""" if pic else ""}</li>'
WIN = lambda t: f'<div class="win">{t}</div>'
MAC = lambda t: f'<div class="mac">{t}</div>'
CL = lambda t: f'<div class="claude">{t}</div>'
CO = lambda t: f'<div class="codex">{t}</div>'
WHO = '<span class="claude">Claude</span><span class="codex">ChatGPT</span>'
PROG = '<span class="claude">Claude Code</span><span class="codex">Codex</span>'
ENTER = '<span class="win"><b>Enter</b></span><span class="mac"><b>Return</b></span>'
four = lambda n, alt, w: WIN(CL(fig(f"{n}-win-claude", alt("Claude Code"), w)) + CO(fig(f"{n}-win-codex", alt("Codex"), w))) + MAC(CL(fig(f"{n}-mac-claude", alt("Claude Code"), w)) + CO(fig(f"{n}-mac-codex", alt("Codex"), w)))

# 1. What you need
swap("<p>The chat uses Claude or ChatGPT, on your own plan. You need <b>one</b> of these:</p>", "<p>The chat works with Claude or ChatGPT, on your own plan. You need <b>one</b> of these:</p>")
swap("OpenAI’s own pages disagree about the Free and Go plans, so don’t count on those.", "A free account may work a little, or not at all.")
swap("<p>Tomada itself doesn’t charge you anything.</p>", "<p>You pay them, not Tomada. Tomada itself is free.</p>")

# 3. The first edit by hand
a = h.index('<li class="step "><div class="say"><h3>Drop a video onto Tomada</h3>'); b = h.index('<li class="step "><div class="say"><h3>Have a look around</h3>')
h = h[:a] + step("Start with your videos", "<p>Open Tomada. It asks <b>What would you like to do first?</b> Under <b>Start with your videos</b>, press <b>Choose files</b> and pick a video.</p><p>Or drag a video from your computer into the window. You can use several at once. They’re put one after the other.</p><p class=\"small\">MP4, MOV, M4V, MKV and WebM videos work.</p>",
    f'<figure style="--w:1280px">{shot("first-start", "Tomada’s first page: What would you like to do first? Choose files is marked, under Start with your videos.")}{shot("first-drop", "A video file being dragged from a folder onto Tomada, which says Drop 1 video to start a project.", second=True)}</figure>') + h[b:]
swap("then <b>Export video</b>.</p></div>", "then <b>Export video</b>.</p><p class=\"small\">Leave <b>Quality</b> on <b>Standard</b>. <b>Draft</b> makes a smaller file to show around, and <b>High</b> a bigger one for uploading.</p></div>")

# 4. The chat
a = h.index('<p class="lead">In the chat you type what you want'); b = h.index('</section><section id="wishes">')
NOTE = '<p class="note">The normal ' + WHO + ' app isn’t enough, even if it’s already on your computer. Do these steps as well.</p>'
h = h[:a] + f'''<p class="lead">In the chat you type what you want, and your film changes in front of you. For that, a small helper program has to be on your computer. Tomada shows you what to do and notices when each step is done. This page goes along with it.</p>
<div class="pick" role="group" aria-label="Which one"><button type="button" data-set="agent" data-value="claude">I have Claude</button><button type="button" data-set="agent" data-value="codex">I have ChatGPT</button></div>
{NOTE}
<ol class="steps">''' + "".join([
    step("Press Set up", '<p>On Tomada’s first page, press <b>Set up</b>. In a film, press <b>Set up the chat</b> on the right.</p><p class="small win">Later you find it under <b>Help</b>: the question mark at the top right of Tomada’s first page. In a film, press the film’s name at the top left, then <b>Help</b>.</p><p class="small mac">Later you find it in the menu at the top of the screen: <b>Help</b>, then <b>Set Up the Chat</b>.</p>',
         f'<figure style="--w:900px">{shot("setup-start", "Tomada’s first page, with Set up marked under Set up the chat.")}</figure>'),
    step("Choose the one you have", '<p>Both do the same in Tomada. <span class="claude">Choose <b>Claude</b>. It needs a paid Claude plan, Pro or higher.</span><span class="codex">Choose <b>Codex</b>. That’s the helper from OpenAI, who make ChatGPT. It needs ChatGPT Plus or higher.</span></p><p>Then press <b>Continue</b>.</p>',
         CL(fig("choose-claude", "Set up the chat: Claude is chosen and Continue is marked.", 560)) + CO(fig("choose-codex", "Set up the chat: Codex is chosen and Continue is marked.", 560))),
    step(f"Install {PROG}", f'<p>Tomada shows one line of text and three small steps. Press <b>Copy</b>, and do what it says.</p><p>The window for typing that opens is called the terminal<span class="win">, on Windows <b>PowerShell</b></span>. It looks old-fashioned, but you only paste the line there and press {ENTER}.</p><p>Text runs through the window. You don’t have to read it. When {PROG} is there, <b>Tomada goes on by itself.</b></p><p class="small codex">At the end it asks <b>Start Codex now?</b> You don’t have to answer. Close the window.</p><p class="small claude"><b>Installation complete!</b> is all you need to see. You can ignore the notes above it<span class="mac">, and the odd colours</span>.</p><p class="small win">If Windows offers more than one PowerShell, take <b>Windows PowerShell</b>.</p>',
         four("install", lambda p: f"Tomada shows the line that installs {p}, with Copy marked.", 560) + four("term-install", lambda p: f"The terminal after {p} was installed.", 700).replace("<figure", '<figure class="after"')),
    step(f"Sign in to {WHO}", f'<p>Tomada now shows a second line. <b>Close the old window</b> and press <b>Copy</b>. Then open a new window the same way, paste the line and press {ENTER}.</p><p>Your browser opens. Sign in there as you always do and allow it. Then go back to Tomada.</p><p class="small">Tomada never sees your password. It only asks {PROG} whether you’re signed in.</p><p class="small claude">The terminal may say <b>Paste code here if prompted</b>. You only need that if the browser shows you a code.</p>',
         four("sign", lambda p: f"Tomada shows the line that signs you in with {p}, with Copy marked.", 560)),
    step("The chat is ready", '<p>Press <b>Done</b>. If no film is open yet, open one.</p><p>Click into the box at the bottom right, type a request such as <b>Cut the first two seconds</b>, and press the <b>arrow</b>. An answer means that everything works.</p>',
         CL(fig("ready-claude", "Tomada says The chat is ready.", 560)) + CO(fig("ready-codex", "Tomada says The chat is ready.", 560)) + '<figure class="after" style="--w:310px">' + shot("chat-typed", "The chat box with Cut the first two seconds typed in, and the arrow marked.") + "</figure>"),
    step(f"If you had {PROG} already", f'<p>Is it installed and signed in? Then there’s only one thing to press: the <b>gear</b>, then <b>Chat</b>, then <b>Connect</b> beside <b>{PROG}</b>.</p>',
         CL(fig("connect-claude", "Settings, Chat: Connect beside Claude Code is marked.", 930)) + CO(fig("connect-codex", "Settings, Chat: Connect beside Codex is marked.", 930)), "aside"),
]) + '</ol><p class="lead">It doesn’t go on? Look at <a href="#wrong">When something is wrong</a>.</p>' + h[b:]

# 5. The first requests
swap("Add a song first with the <b>+</b> beside <b>Media</b>. Tomada 0.7.0 takes M4A and WAV files there, but not MP3.", "Add a song first with the <b>+</b> beside <b>Media</b>.")
swap("It leaves an “um” in when it runs into the next word, so expect some to stay.", "It leaves an “um” in when it runs into the next word, so expect some to stay. Ums are only found in English. Pauses are found in every language.")

# 6. When something is wrong
a = h.index("<details><summary>It says “Not installed”</summary>"); b = h.index("<details><summary>No answer comes</summary>")
def d(q, body, pic=""): return f'<details><summary>{q}</summary><div class="fix"><div>{body}</div>{pic}</div></details>'
h = h[:a] + "".join([
    d("The setup says “Not there yet.”", f'<p>Tomada has looked for two minutes and hasn’t found {PROG}.</p><ol><li>Look at the terminal. Is it still working? Give it time.</li><li>Does it show an error, often in red? Close the window and do the three steps once more.</li><li>Still an error? In Tomada, press <b>Help with errors</b>. It opens the page of the maker.</li></ol>', WIN(CL(fig("slow-install-claude", "The setup says Not there yet, and offers Help with errors.", 560)) + CO(fig("slow-install-codex", "The setup says Not there yet, and offers Help with errors.", 560)))),
    d("The setup says “Not signed in yet.”, or no browser opens", '<ol><li>Close the terminal and open a new one. In the old one the line may not work.</li><li>In Tomada press <b>Copy</b> again, paste the line and press ' + ENTER + '.</li><li>Finish signing in in the browser. Then go back to Tomada.</li></ol>', WIN(CL(fig("slow-sign-claude", "The setup says Not signed in yet, and says what to do.", 560)) + CO(fig("slow-sign-codex", "The setup says Not signed in yet, and says what to do.", 560)))),
    d("The chat says “isn’t signed in”", '<p>Press <b>Sign in</b> beside it. Tomada shows you the line for it, as in <a href="#chat">step 4</a>. Then send your request again.</p>', fig("fix-signed-out", "The chat says that Claude Code isn’t signed in, with Sign in marked.", 340)),
    d("“This account can’t use Claude Code”, or Codex. “It needs a paid plan.”", '<p>You’re signed in, but your plan doesn’t include it. For Claude you need Pro or higher, for ChatGPT Plus or higher.</p><p>Do you have another account that’s paid? Press <b>Sign in</b> and use that one.</p>'),
    d("Settings say “Not installed”", '<p>Tomada can’t find Claude Code or Codex on your computer. Press <b>Set up</b> beside the one you want.</p><p>The normal Claude or ChatGPT app isn’t enough. The helper is a program of its own.</p>', fig("fix-not-installed", "Settings, Chat: both say Not installed, and Set up is beside each.", 930)),
    d("It asks “Try Codex …?”", '<p>Your Codex is newer than the ones Tomada was checked with. Tomada turns off the new things it finds in it. Still, such a Codex could read files outside your film, or send them out.</p><p><b>Allow</b> uses it. Tomada won’t ask again for that version. With <b>Decline</b> nothing is sent. You can use Claude, or wait for a newer Tomada.</p>', fig("fix-newer", "The chat asks: Try Codex? With Allow and Decline.", 340)),
]) + h[b:]
swap("<li>If you see <b>Try again</b>, press it.</li>", "<li>If you see <b>Try again</b>, press it. If it says that Claude Code or Codex stopped, just send your request again.</li>")
a = h.index("<details><summary>“This Codex version isn’t supported yet”</summary>"); b = h.index("<details><summary>A video is missing, or says “Moved”</summary>"); h = h[:a] + h[b:]
swap("Tomada 0.7.0 takes MP4, MOV, MKV and WebM videos, M4A and WAV sound, and PNG, JPG and WebP pictures. It doesn’t take MP3 files yet when you add them yourself. Save the song as M4A or WAV with another app first.",
     "Tomada takes these kinds of files:</p><ul><li><b>Videos:</b> MP4, MOV, M4V, MKV and WebM</li><li><b>Sound:</b> MP3, M4A, WAV, FLAC, AAC and OGG</li><li><b>Pictures:</b> PNG, JPG and WebP</li></ul><p>For any other kind, save it as one of these with another app first. Surround sound doesn’t work yet, only mono and stereo.")
swap("For Tomada 0.7.0, checked on 25 December 2026.", "For Tomada 0.8.0, checked on 26 December 2026.")
swap("Pictures of the app are from Windows. On a Mac it looks almost the same.", "Most pictures of the app are from Windows. On a Mac it looks almost the same.")
for name in size:  # the pictures that stay in their place
    m = re.search(rf'<span class="shot( second)?"><img src="img/{name}\.webp" width="\d+" height="\d+" alt="([^"]*)" loading="lazy">(<i [^>]*></i>)*</span>', h)
    if m: h = h.replace(m.group(0), shot(name, m.group(2), second=bool(m.group(1))))
if "0.7.0" in h: raise SystemExit("0.7.0 is still there")
(new / "index.html").write_text(h, encoding="utf-8", newline="\n")
css = (new / "start.css").read_text(encoding="utf-8")
css = css.replace(".shot.second{margin-top:18px}", ".shot.second,.after{margin-top:18px}").replace(".fix p+ol,.fix li+li{margin-top:.6em}", ".fix p+ol,.fix li+li{margin-top:.6em}.fix ul{margin:.8em 0;padding-left:1.2em}.fix ul li+li{margin-top:.3em}")
(new / "start.css").write_text(css, encoding="utf-8", newline="\n")
used = sorted(set(re.findall(r'"img/([^"]+)"', h))); have = {p.name for p in (new / "img").glob("*")} if (new / "img").exists() else set()
print("missing pictures:", [u for u in used if u not in have]); print("not used:", sorted(have - set(used)))
