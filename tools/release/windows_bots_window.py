import ctypes as C, json, os, shutil, struct, subprocess, sys, threading, time, zlib
from ctypes import wintypes as W
folder, label, want = sys.argv[1], sys.argv[2], sys.argv[3]
B=os.path.dirname(folder); H=B+"\\home-"+label
u=C.WinDLL("user32",use_last_error=True); g=C.WinDLL("gdi32"); u.SetProcessDPIAware()
for f in (u.GetDC,g.CreateCompatibleDC,g.CreateCompatibleBitmap,g.SelectObject,u.GetForegroundWindow,u.SetWinEventHook): f.restype=C.c_void_p
g.CreateCompatibleDC.argtypes=[C.c_void_p]; g.CreateCompatibleBitmap.argtypes=[C.c_void_p,C.c_int,C.c_int]; g.SelectObject.argtypes=[C.c_void_p]*2
g.BitBlt.argtypes=[C.c_void_p,C.c_int,C.c_int,C.c_int,C.c_int,C.c_void_p,C.c_int,C.c_int,C.c_uint]
g.GetDIBits.argtypes=[C.c_void_p,C.c_void_p,C.c_uint,C.c_uint,C.c_void_p,C.c_void_p,C.c_uint]
CB=C.WINFUNCTYPE(None,C.c_void_p,W.DWORD,C.c_void_p,W.LONG,W.LONG,W.DWORD,W.DWORD)
u.SetWinEventHook.argtypes=[W.DWORD,W.DWORD,C.c_void_p,CB,W.DWORD,W.DWORD,W.DWORD]
CONSOLES={"ConsoleWindowClass","CASCADIA_HOSTING_WINDOW_CLASS"}
def cls(h):
    b=C.create_unicode_buffer(99); u.GetClassNameW(C.c_void_p(h),b,99); return b.value
t0=time.time(); shown=[]; fore=[]; before=set(); on=False
def every():
    out=[]
    @C.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
    def each(h,_):
        if u.IsWindowVisible(h): out.append(h)
        return True
    u.EnumWindows(each,0); return out
@CB
def heard(_,event,h,obj,child,thread,when):
    if not on or obj!=0 or not h: return
    if event==0x8002 and cls(h) in CONSOLES: shown.append((round(time.time()-t0,2),h))
    if event==3: fore.append((round(time.time()-t0,2),cls(h)))
def pump():
    u.SetWinEventHook(3,3,None,heard,0,0,0); u.SetWinEventHook(0x8002,0x8002,None,heard,0,0,0)
    m=W.MSG()
    while u.GetMessageW(C.byref(m),None,0,0)>0: u.DispatchMessageW(C.byref(m))
polled=set()
def poll():
    while True:
        if on:
            for h in every():
                if h not in before and h not in polled and cls(h) in CONSOLES: polled.add(h)
        time.sleep(.004)
starts={}
def watch():
    k=C.WinDLL("kernel32"); k.CreateToolhelp32Snapshot.restype=C.c_void_p
    class E(C.Structure): _fields_=[("n",W.DWORD),("u",W.DWORD),("pid",W.DWORD),("heap",C.c_size_t),("m",W.DWORD),("t",W.DWORD),("parent",W.DWORD),("pri",W.LONG),("f",W.DWORD),("exe",W.WCHAR*260)]
    k.Process32FirstW.argtypes=k.Process32NextW.argtypes=[C.c_void_p,C.POINTER(E)]; k.CloseHandle.argtypes=[C.c_void_p]
    while True:
        s=k.CreateToolhelp32Snapshot(2,0); e=E(); e.n=C.sizeof(E); more=k.Process32FirstW(s,C.byref(e))
        while more:
            if on and e.pid not in starts and e.exe.lower() in ("claude.exe","opencode.exe","codex.exe","node.exe","conhost.exe","openconsole.exe","git.exe","where.exe"): starts[e.pid]=(e.exe.lower(),e.parent)
            more=k.Process32NextW(s,C.byref(e))
        k.CloseHandle(s); time.sleep(.01)
def picture(name):
    w,t=u.GetSystemMetrics(0),u.GetSystemMetrics(1); d=u.GetDC(None); m=g.CreateCompatibleDC(d); b=g.CreateCompatibleBitmap(d,w,t); g.SelectObject(m,b); g.BitBlt(m,0,0,w,t,d,0,0,0x00CC0020)
    buf=C.create_string_buffer(w*t*4); hd=C.create_string_buffer(struct.pack("<IiiHHIIiiII",40,w,-t,1,32,0,0,0,0,0,0)); g.GetDIBits(m,b,0,t,buf,hd,0)
    raw=bytearray(buf.raw); raw[0::4],raw[2::4]=raw[2::4],raw[0::4]; raw[3::4]=b"\xff"*(w*t)
    rows=b"".join(b"\0"+bytes(raw[i*w*4:(i+1)*w*4]) for i in range(t)); ck=lambda k,v:struct.pack(">I",len(v))+k+v+struct.pack(">I",zlib.crc32(k+v))
    open(f"{B}\\{label}-{name}.png","wb").write(b"\x89PNG\r\n\x1a\n"+ck(b"IHDR",struct.pack(">IIBBBBB",w,t,8,6,0,0,0))+ck(b"IDAT",zlib.compress(rows,3))+ck(b"IEND",b""))
def key(vk): u.keybd_event(vk,0,0,0); time.sleep(.05); u.keybd_event(vk,0,2,0)
def raise_(h):
    key(0x12); u.ShowWindow(h,9); u.SetForegroundWindow(h); time.sleep(.6)
shutil.rmtree(H,True); c=H+r"\kelvin\10.0"; os.makedirs(c); os.makedirs(H+r"\tmp")
for k in("sym","fp","design-block"): open(f"{c}\\{k}-lib-table","w").write(f"({k.replace('-','_')}_lib_table (version 7))\n")
json.dump({"meta":{"version":4},"do_not_show_again":{"data_collection_prompt":True,"update_check_prompt":True}},open(c+r"\kicad_common.json","w")); open(c+r"\kicad.json","w").write("{}")
json.dump({"update":{"checked":int(time.time()),"enabled":False,"install":False}},open(c+r"\kelvin.json","w"))
e={k:v for k,v in os.environ.items() if not k.upper().startswith(("KELVIN","KICAD","CLAUDE","ANTHROPIC"))}; e.update(APPDATA=H,LOCALAPPDATA=H,USERPROFILE=H,HOME=H,TEMP=H+r"\tmp",TMP=H+r"\tmp")
before=set(every())
for f in (pump,poll,watch): threading.Thread(target=f,daemon=True).start()
time.sleep(1); on=True
app=subprocess.Popen([folder+r"\Kelvin.exe"],env=e,creationflags=0x8,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
h=None
while not h and time.time()-t0<60:
    time.sleep(.5); new=[x for x in every() if x not in before and cls(x)=="Window Class"]; h=new[0] if new else None
print(label,"window",h,round(time.time()-t0,1)); assert h,"no Kelvin window"
time.sleep(6); raise_(h); picture("start")
time.sleep(4); raise_(h); picture("bots"); time.sleep(12); picture("bots-later")
quiet_at=(len(shown),len(polled))
pad=subprocess.Popen(["mspaint.exe"]); time.sleep(4)
for n in range(6):
    other=[x for x in every() if x not in before and x!=h and cls(x) not in CONSOLES and cls(x)!="Window Class"]
    if other: raise_(other[0]); time.sleep(1.5)
    raise_(h); time.sleep(3)
picture("refocused"); on=False
names=[n for n,_ in starts.values()]; count={n:names.count(n) for n in set(names)}
print(label,"starts",count,"| console windows: heard",len(shown),"polled",len(polled),"| on the Bots screen before the other window",quiet_at,"| foreground",len(fore),fore[:24])
subprocess.run(["taskkill","/F","/IM","kelvin-app.exe"],capture_output=True); pad.kill(); subprocess.run(["taskkill","/F","/IM","mspaint.exe"],capture_output=True)
windows=max(len(shown),len(polled)); asked=count.get("claude.exe",0)+count.get("opencode.exe",0)+count.get("codex.exe",0)+count.get("node.exe",0)
ok=(windows>=3 if want=="flash" else windows==0) and asked>=(1 if want=="flash" else 6)
print(label,"RESULT","ok" if ok else "FAILED","wanted",want,"windows",windows,"agent starts",asked); sys.exit(not ok)
