# engines.py <engine.exe> <film...>: live04/heavy.py, and beside it what the engine's timing lines say of the play itself, and its memory on the card.
# HEAVY_FILMS: the films' folder; HEAVY_ERR: where all lines are kept; HEAVY_ADAPTER: the card, empty for any. The rest is as it was: the live preview of the founder's heavy film (my copy) from 9 to 16 s at 60 a second, without a window. Hold the lock.
# HEAVY_HOME: a folder of its own for what the engine keeps, as the copies of loop/many-clips; HEAVY_WAYS: cold,jump or one of them; HEAVY_NOTE: what stands before each line.
# Two ways: "cold" plays there as soon as the project is open; "jump" rests at 0 s for 3 s, then jumps in. What it waited for: the engine's own lines.
import re,sys,os,subprocess as sp,json,time,threading,urllib.request,struct,sqlite3,psutil
R=os.environ.get('HEAVY_FILMS','D:/tomada-dev/lab/films/demo-heavy'); X=sys.argv[1]; D=os.path.dirname(X); A,B,FPS,W,H=540,960,60,1280,720
env=dict(os.environ,TOMADA_TIMING='1',TOMADA_ADAPTER=os.environ.get('HEAVY_ADAPTER','nvidia'),TOMADA_HOME=(HOME:=os.environ.get('HEAVY_HOME',r'D:\tomada-dev\live04\home')),PATH=D+';'+os.environ['PATH'])
NOTE=os.environ.get('HEAVY_NOTE','')
def seen(mine,start):
    """What somebody watching sees, as the app shows it: at each of the 60 moments a second the newest picture there is that the clock has reached. mine: (arrived, frame).
    Different pictures in each second of play, how late the one on screen is at each moment in ms, and the longest one stood, in ms and from when."""
    mine=sorted(mine); i=0; there=[]; on=A; last=None; per=[0]*((B-A)//FPS); late=[]; stood=(0,0); since=0
    for k in range(B-A):
        now=start+k/FPS
        while i<len(mine) and mine[i][0]<=now: there.append(mine[i][1]); i+=1
        due=[f for f in there if f<=A+k]; new=max([on]+due); there=[f for f in there if f>A+k]
        if new!=last:
            if last is not None: stood=max(stood,(k-since,since))
            last,since=new,k; per[k//FPS]+=1
        on=new; late.append((A+k-on)*1000/FPS)
    stood=max(stood,(B-A-since,since)); return per,late,(stood[0]*1000/FPS,A/FPS+stood[1]/FPS)
def spent(lines):
    """The engine's timing lines: how many pictures were drawn, and for each part its ms for every one of them, in the middle and at the 95th of 100, zeros where a picture has none."""
    rows=[{n.strip():float(v) for n,v in re.findall(r'(?:: |\| )([a-zA-Z]+: [^|]*?) ([\d.]+) ms x\d+',l)} for l in lines if 'timing, frames' in l]
    out={}
    for n in dict.fromkeys(k for q in rows for k in q): v=sorted(q.get(n,0) for q in rows); out[n]=(sum(v)/len(v),v[len(v)//2],v[int(len(v)*.95)])
    return len(rows),out
def graphics(pid,out):
    """The engine's own memory on the cards, in MB, once a second for the seconds of the play."""
    t=sp.run(['typeperf',rf'\GPU Process Memory(pid_{pid}_*)\Dedicated Usage','-si','1','-sc',str((B-A)//FPS-1)],capture_output=True,text=True,errors='replace',creationflags=0x4000|0x08000000).stdout
    for l in t.splitlines():
        v=re.findall(r'"([^"]*)"',l)
        if len(v)>1 and v[0][:1].isdigit():
            try: out.append(sum(float(x) for x in v[1:] if x.strip())/2**20)
            except ValueError: pass
def copies():
    f=[os.path.join(d,n) for d,_,ns in os.walk(HOME+'/copies') for n in ns]; return f'{len(f)} files, {sum(map(os.path.getsize,f))/2**20:.0f} MB'
if sys.argv[1:]==['check']:
    every=[(k/FPS,A+k) for k in range(B-A)]; per,late,stood=seen(every,0); assert per==[60]*7 and max(late)==0 and round(stood[0])==17
    per,late,_=seen(every[::4],0); assert per==[15]*7 and round(max(late))==50                       # every fourth picture
    per,late,stood=seen([(t+.499,f) for t,f in every],0); assert round(max(late))==500 and per[1]==60          # all half a second late: smooth, but behind
    per,late,stood=seen([e for e in every if not 60<=e[1]-A<180],0); assert per[1:3]==[0,0] and round(stood[0])==2017 and round(stood[1],1)==10.0  # two seconds of nothing
    per,late,_=seen([(0,f) for f in range(A,B)],0); assert per==[60]*7 and max(late)==0             # all there early: each at its time
    n,t=spent(['[tomada] timing, frames, 1 frames: decode: stop the decoders 0.0 ms x1 (0.01 ms each) | prepare: check the media files 3.2 ms x1 (3.15 ms each) | gpu: wait for the frame 43.9 ms x1 (43.94 ms each)','[tomada] timing, frames, 1 frames: prepare: check the media files 1.0 ms x2 (0.50 ms each)','other'])
    assert n==2 and round(t['prepare: check the media files'][0],1)==2.1 and round(t['gpu: wait for the frame'][0],2)==21.95 and 'decode: stop the decoders' in t,t
    print('check ok'); sys.exit()
def run(film,way):
    had=copies()
    rev=sqlite3.connect(f'file:{R}/{film}.toma?mode=ro',uri=True).execute("select tip from branches where name='main'").fetchone()[0]
    p=sp.Popen([X,'--live','--no-app','--root',R],stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE,env=env,creationflags=0x4000|0x08000000); err=[]; got=[]; said=[]
    threading.Thread(target=lambda:[err.append(l.decode('utf-8','replace').rstrip()) for l in p.stderr],daemon=True).start()
    say=lambda **k:(p.stdin.write(json.dumps(k).encode()+b'\n'),p.stdin.flush())
    try:
        time.sleep(3); say(do='open',id=1,project=film+'.toma',width=W,height=H); o=json.loads(p.stdout.readline())
        if 'opened' not in o: return print(film,way,'NOT OPENED',o)
        threading.Thread(target=lambda:[said.append(l.decode()) for l in p.stdout],daemon=True).start()
        s=urllib.request.urlopen(o['opened']['stream'],timeout=60)
        def read():
            try:
                while len(b:=s.read(64))==64: m,i,f,r,a,c,part=struct.unpack('<4s6i',b[:28]); s.read(a*c*4); got.append((time.time(),i,f,part))
            except Exception: pass
        threading.Thread(target=read,daemon=True).start()
        if way=='jump': say(do='show',id=2,frame=0,revision=rev,width=W,height=H); time.sleep(3)
        say(do='play',id=3,frame=A,revision=rev,width=W,height=H); t0=time.time()
        while not any(g[1]==3 for g in got) and time.time()-t0<20: time.sleep(.002)
        start=time.time(); q=psutil.Process(p.pid); most=0; from_=len(err); card=[]; watch=threading.Thread(target=graphics,args=(p.pid,card)); watch.start()
        for k in range(B-A):
            say(do='at',frame=A+k); most=max(most,len(q.children())) if k%30==0 else most; time.sleep(max(0,start+(k+1)/FPS-time.time()))
        play=err[from_:]; mine=[(t,f) for t,i,f,part in got if i==3 and A<=f<B]; sharp={f for t,i,f,part in got if i==3 and part==1}; good=sorted({f for t,f in mine if t<=start+(f-A+1)/FPS+.02}); times=sorted([start]+[t for t,f in mine if start<t<start+(B-A)/FPS]+[start+(B-A)/FPS])
        gap,at=max((b-a,a-start) for a,b in zip(times,times[1:])); per,late,stood=seen(mine,start); ls=sorted(late)
        print(f'{NOTE}{film:9} {way:5} first picture {start-t0:5.2f} s | SHOWN in each second from 9 (of 60): {per} | longest pause {stood[0]:.0f} ms at {stood[1]:.1f} s | late: half the time {ls[len(ls)//2]:.0f} ms, 95 % {ls[int(len(ls)*.95)]:.0f}, most {ls[-1]:.0f} | on time {len(good):3}/{B-A} | longest without a new one from the engine {gap*1000:.0f} ms at {9+at:.1f} s | gives up in the app: {gap>=4} | FFmpegs at most {most} | marked sharp {len(sharp&set(good))} | copies on disk before: {had}',flush=True)
        n,t=spent(play); watch.join(12); cpu=q.memory_info().private/2**20
        print(f"      {n} pictures drawn in the play, ms for each (mean, middle, 95 %): "+' | '.join(f"{k} {a:.1f}, {b:.1f}, {c:.1f}" for k,(a,b,c) in sorted(t.items(),key=lambda x:-x[1][0]) if a>=.5 or k in ('gpu: wait for the frame','prepare: check the media files')),flush=True)
        print(f"      on the card: {f'most {max(card):.0f} MB, middle {sorted(card)[len(card)//2]:.0f} MB, {len(card)} readings' if card else 'NOT READ'}; the engine's own memory {cpu:.0f} MB",flush=True)
        say(do='rest',id=4); say(do='close',id=5); p.stdin.close(); p.wait(8)
    finally: p.kill()
    with open(os.environ.get('HEAVY_ERR',R+'/heavy-err.txt'),'a',encoding='utf-8') as f: f.write(f'== {NOTE}{X} {film} {way}\n'+'\n'.join(err+said)+'\n')
    print(f"      {sum('no frame for' in l for l in err)} lines 'no frame for', {sum('without a frame, spent on' in l for l in err)} 'handed over after'; copies after: {copies()}; "+next((l for l in err if 'adapter:' in l),'no adapter line'),flush=True)
    for l in [l for l in err if 'no frame for' in l][:2]+[l for l in err if 'timing' in l][-2:]+[l for l in said if 'failed' in l][:2]: print('     ',l[:420],flush=True)
for film in sys.argv[2:]:
    for way in os.environ.get('HEAVY_WAYS','cold,jump').split(','): run(film,way)
