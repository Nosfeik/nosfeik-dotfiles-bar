#!/usr/bin/env python3
"""Isolated end-to-end benchmark. Run after release build: python tools/bench_round2.py before.
Needs Xvfb, i3, xdotool, dbus-daemon, Pillow; /proc CPU ticks include every daemon thread.
Typing-only: AYLUR_BENCH_TYPING_ONLY=1 AYLUR_BENCH_PICOM=1 AYLUR_BENCH_RUNS=5
AYLUR_BENCH_SCALE=1 python tools/bench_round2.py typing-1
Optional diagnostic runs: AYLUR_X11_TRACE=1 AYLUR_BENCH_WIRE_TRACE=1.
Do not use diagnostic/proxy runs for CPU comparisons; run benchmarks sequentially.
"""
import json, os, pathlib, socket, subprocess, sys, tempfile, time
ROOT = pathlib.Path(__file__).resolve().parents[1]
os.chdir(ROOT)
out = ROOT / 'target/bench' / sys.argv[1]
out.mkdir(parents=True, exist_ok=True)
env = os.environ.copy()
env.update(AYLUR_SHELL_SCALE=env.get('AYLUR_BENCH_SCALE', '1.6'), AYLUR_SHELL_ASSETS=str(ROOT.parent / 'eww/assets'))
HZ = os.sysconf('SC_CLK_TCK')
def cpu(pid):
    s = pathlib.Path(f'/proc/{pid}/stat').read_text().split(') ', 1)[1].split()
    return (int(s[11]) + int(s[12])) / HZ
def run(*args, check=True):
    return subprocess.run(args, env=env, text=True, capture_output=True, check=check).stdout.strip()
def wait_for(f, timeout=10):
    deadline = time.monotonic()+timeout
    while time.monotonic()<deadline:
        v=f()
        if v: return v
        time.sleep(.005)
    raise RuntimeError('timeout')
def closed(name):
    try:
        wait_for(lambda: not wins(name), 2)
        return True
    except RuntimeError:
        return False
def wins(name):
    return run('xdotool','search','--onlyvisible','--name',f'^{name}$',check=False).split()
def command(*args):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(10)
        s.connect(env['XDG_RUNTIME_DIR']+'/aylur-shell.sock')
        s.sendall((json.dumps(args)+'\n').encode())
        reply=s.recv(4096)
        if args[0]=='dump': return json.loads(reply)
        if not reply.startswith(b'ok'): raise RuntimeError(reply)
def mem(pid):
    d={}
    for l in pathlib.Path(f'/proc/{pid}/smaps_rollup').read_text().splitlines():
        if l.startswith(('Rss:', 'Pss:')): d[l.split(':')[0]]=int(l.split()[1])
    return d
with tempfile.TemporaryDirectory(prefix='aylur-bench-') as tmp:
    env['XDG_RUNTIME_DIR']=tmp
    env['XDG_CACHE_HOME']=tmp+'/cache'
    env['XDG_CONFIG_HOME']=tmp+'/config'
    from PIL import Image
    walls=pathlib.Path(tmp,'config/wallpapers'); walls.mkdir(parents=True)
    for source in sorted((ROOT.parent/'eww/assets/wallpapers').glob('*.jpeg')):
        (walls/source.name).symlink_to(source)
    pathlib.Path(tmp,'config/wallpaper').symlink_to(walls/'7.jpeg')
    assets=pathlib.Path(tmp,'assets'); assets.mkdir()
    for source in (ROOT.parent/'eww/assets').iterdir():
        if source.name!='wallpaper.png': (assets/source.name).symlink_to(source)
    with Image.open(walls/'7.jpeg') as image:
        image.resize((640,round(image.height*640/image.width))).save(assets/'wallpaper.png')
    env['AYLUR_SHELL_ASSETS']=str(assets)
    display=pathlib.Path(tmp)/'display'
    log=open(out/'session.log','w')
    env['DBUS_SESSION_BUS_ADDRESS']='unix:path='+tmp+'/bus'
    env.pop('DBUS_SESSION_BUS_PID',None)
    env.pop('I3SOCK',None)
    private_bus=subprocess.Popen(['dbus-daemon','--session','--nofork','--address='+env['DBUS_SESSION_BUS_ADDRESS']],env=env,stdout=log,stderr=log)
    with open(display,'w') as fd:
        xvfb=subprocess.Popen(['Xvfb','-extension','GLX','-displayfd',str(fd.fileno()),'-screen','0','2560x1600x24','-nolisten','tcp'],env=env,pass_fds=(fd.fileno(),),stdout=log,stderr=log)
    processes=[private_bus,xvfb]
    trace_listener=None
    try:
        wait_for(lambda: pathlib.Path(tmp,'bus').exists())
        wait_for(lambda: display.read_text().strip())
        env['DISPLAY']=':'+display.read_text().strip()
        cfg=pathlib.Path(tmp)/'i3.conf'
        cfg.write_text('font pango:monospace 8\nfocus_follows_mouse no\nfor_window [class="aylur-shell"] floating enable, border pixel 0, move position 0 0\n')
        wm=subprocess.Popen(['i3','-c',str(cfg)],env=env,stdout=log,stderr=log); processes.append(wm)
        env['I3SOCK']=str(wait_for(lambda: next(pathlib.Path(tmp,'i3').glob('ipc-socket.*'),None)))
        time.sleep(.3)
        print('session',tmp, env['DISPLAY'], flush=True)
        if env.get('AYLUR_BENCH_PICOM'):
            compositor=subprocess.Popen(['picom','--backend','xrender','--config','/dev/null'],env=env,stdout=log,stderr=log)
            processes.append(compositor)
            time.sleep(.3)
            if compositor.poll() is not None:
                raise RuntimeError('picom exited: '+(out/'session.log').read_text())
        start=time.monotonic()
        app_env=env.copy()
        if env.get('AYLUR_BENCH_WIRE_TRACE'):
            from x11_wire_trace import start as start_trace
            app_env['DISPLAY'], trace_listener = start_trace(env['DISPLAY'], out/'wire.jsonl')
        app=subprocess.Popen([env.get('AYLUR_BENCH_BINARY','target/release/aylur-shell')],env=app_env,stdout=log,stderr=log); processes.append(app)
        def ready():
            if app.poll() is not None: raise RuntimeError('daemon exited: '+(out/'session.log').read_text())
            return pathlib.Path(tmp,'aylur-shell.sock').exists()
        wait_for(ready)
        command('bar','left')
        wait_for(lambda: wins('bar_left') or wins('bar_top'))
        results={'startup_ms':(time.monotonic()-start)*1000,'scale':float(env['AYLUR_SHELL_SCALE']),'picom':bool(env.get('AYLUR_BENCH_PICOM')),'screen':'2560x1600','idle_seconds':float(env.get('AYLUR_BENCH_IDLE_SECONDS','0' if env.get('AYLUR_BENCH_TYPING_ONLY') else '60'))}
        time.sleep(2)
        results['idle_memory_kib']=mem(app.pid)
        a,b=cpu(app.pid),time.monotonic()
        # Split long idle waits so orchestration can remain responsive.
        remaining=results['idle_seconds']
        while remaining>0:
            delay=min(30,remaining); time.sleep(delay); remaining-=delay
        results['idle_cpu_seconds']=cpu(app.pid)-a
        results['idle_cpu_percent']=results['idle_cpu_seconds']/(time.monotonic()-b)*100
        if not env.get('AYLUR_BENCH_TYPING_ONLY'):
            # Attribute cold thumbnail work separately, then benchmark warmed cycles.
            cold_cpu=cpu(app.pid); cold_at=time.monotonic(); peak=mem(app.pid)['Rss']
            for _ in range(5):
                command('open','wallpapers'); time.sleep(.04)
                peak=max(peak,mem(app.pid)['Rss'])
                command('close','wallpapers')
            def thumbnails_ready():
                try: value=command('dump','wallpapers')
                except (ValueError,RuntimeError): return False
                return value['count']==7 and all(item['thumb'] and pathlib.Path(item['thumb']).is_file() for row in value['rows'] for item in row)
            deadline=time.monotonic()+30
            while not thumbnails_ready():
                peak=max(peak,mem(app.pid)['Rss'])
                if time.monotonic()>deadline: raise RuntimeError('thumbnail generation did not finish')
                time.sleep(.02)
            time.sleep(.7)
            results['cold_wallpapers']={'cpu_ms':(cpu(app.pid)-cold_cpu)*1000,'elapsed_ms':(time.monotonic()-cold_at)*1000,'peak_rss_kib':peak}
            results['popups']={}
            for name in ['systray','tray_menu','rog','calendar','media','quicksettings','powermenu','app_launcher','clipboard','wallpapers','display','keyboard']:
                a=cpu(app.pid)
                x_before=cpu(xvfb.pid)
                p_before=cpu(compositor.pid) if env.get('AYLUR_BENCH_PICOM') else 0
                geometries=[]
                window_ids=[]
                for _ in range(5):
                    command('open',name)
                    ids=wait_for(lambda: wins(name))
                    window_ids.append(ids[0])
                    time.sleep(.15)
                    geometries.append(run('xdotool','getwindowgeometry','--shell',ids[0]))
                    command('close',name)
                    wait_for(lambda: not wins(name))
                    time.sleep(.15) # include compositor work after unmap/destroy
                results['popups'][name]={'cpu_ms_per_cycle':(cpu(app.pid)-a)*1000/5,'geometry':geometries[-1],
                    'xvfb_cpu_ms_per_cycle':(cpu(xvfb.pid)-x_before)*1000/5,
                    'picom_cpu_ms_per_cycle':(cpu(compositor.pid)-p_before)*1000/5 if env.get('AYLUR_BENCH_PICOM') else 0,
                    'window_ids':window_ids}
        command('open','app_launcher')
        win=wait_for(lambda: wins('app_launcher'))[0]
        time.sleep(.5)
        results['launcher_memory_kib']=mem(app.pid)
        damage_monitor=None
        composite_monitor=None
        if env.get('AYLUR_BENCH_WIRE_TRACE'):
            from x11_wire_trace import DamageMonitor
            damage_monitor=DamageMonitor(env['DISPLAY'],win)
            if env.get('AYLUR_BENCH_PICOM'):
                composite_monitor=DamageMonitor(env['DISPLAY'],'overlay')
        results['typing_runs']=[]
        results['typing_protocol']='20 x (burp + 4 BackSpace), 30 ms/key, 160 keys' if env.get('AYLUR_BENCH_TYPING_ONLY') else '160 x a, 30 ms/key'
        results['binary']=app.args[0]
        for trial in range(int(env.get('AYLUR_BENCH_RUNS','1'))):
            time.sleep(.6)
            if damage_monitor: damage_monitor.read()
            if composite_monitor: composite_monitor.read()
            typing_start=time.monotonic()
            a,b=cpu(app.pid),cpu(xvfb.pid)
            if env.get('AYLUR_BENCH_TYPING_ONLY'):
                for _ in range(20):
                    run('xdotool','type','--window',win,'--delay','30','burp')
                    run('xdotool','key','--window',win,'--delay','30',*(['BackSpace']*4))
            else:
                run('xdotool','type','--window',win,'--delay','30','a'*160)
            time.sleep(.2)
            results['typing_runs'].append({'start':typing_start,'end':time.monotonic(),'bar_cpu_ms':round((cpu(app.pid)-a)*1000,3),
                                           'xvfb_cpu_ms':round((cpu(xvfb.pid)-b)*1000,3)})
            if damage_monitor:
                results['typing_runs'][-1]['xdamage']=damage_monitor.read()
            if composite_monitor:
                results['typing_runs'][-1]['composite_damage']=composite_monitor.read()
        results['typing_cpu_ms_per_key']=sum(r['bar_cpu_ms'] for r in results['typing_runs'])/len(results['typing_runs'])/160
        results['typing_xvfb_cpu_ms']=sum(r['xvfb_cpu_ms'] for r in results['typing_runs'])/len(results['typing_runs'])
        if damage_monitor: damage_monitor.close()
        if composite_monitor: composite_monitor.close()
        command('close-all')
        if env.get('AYLUR_BENCH_CHECKS') and not env.get('AYLUR_BENCH_TYPING_ONLY'):
            import ctypes as C
            lib=C.CDLL('libX11.so.6')
            class XImage(C.Structure):
                _fields_=[('width',C.c_int),('height',C.c_int),('xoffset',C.c_int),('format',C.c_int),('data',C.c_void_p),('byte_order',C.c_int),('bitmap_unit',C.c_int),('bitmap_bit_order',C.c_int),('bitmap_pad',C.c_int),('depth',C.c_int),('bytes_per_line',C.c_int),('bits_per_pixel',C.c_int)]
            lib.XOpenDisplay.argtypes=[C.c_char_p]; lib.XOpenDisplay.restype=C.c_void_p
            lib.XGetImage.argtypes=[C.c_void_p,C.c_ulong,C.c_int,C.c_int,C.c_uint,C.c_uint,C.c_ulong,C.c_int]; lib.XGetImage.restype=C.POINTER(XImage)
            lib.XDestroyImage.argtypes=[C.POINTER(XImage)]
            lib.XCloseDisplay.argtypes=[C.c_void_p]
            display_handle=lib.XOpenDisplay(env['DISPLAY'].encode())
            results['checks']={}
            try:
                for side in ['left','top']:
                    command('bar',side)
                    time.sleep(.2)
                    for name in results['popups']:
                        command('open',name)
                        win=wait_for(lambda: wins(name))[0]
                        time.sleep(.3)
                        g=dict(l.split('=',1) for l in run('xdotool','getwindowgeometry','--shell',win).splitlines())
                        image=lib.XGetImage(display_handle,int(win),0,0,int(g['WIDTH']),int(g['HEIGHT']),0xffffffff,2)
                        if not image: raise RuntimeError('XGetImage failed')
                        im=image.contents
                        shot=Image.frombytes('RGBA',(im.width,im.height),C.string_at(im.data,im.bytes_per_line*im.height),'raw','BGRA',im.bytes_per_line)
                        lib.XDestroyImage(image)
                        shot.save(out/f'{side}-{name}.png')
                        # XGetImage returns premultiplied ARGB; the power dimmer
                        # is a separate server-color surface behind this panel.
                        alpha=shot.getchannel('A')
                        if name=='powermenu': alpha=alpha.point(lambda a:a+(191*(255-a)+127)//255)
                        box=alpha.point(lambda a:255 if a>200 else 0).getbbox()
                        if box: box=[box[0]+int(g['X']),box[1]+int(g['Y']),box[2]+int(g['X']),box[3]+int(g['Y'])]
                        check={'panel_box_root':box,'geometry':g,'focus':run('xdotool','getwindowfocus',check=False)==win}
                        if box and name in ['calendar','app_launcher']:
                            dx,dy=(50,25) if name=='calendar' else (250,120)
                            run('xdotool','mousemove',str(box[0]+dx),str(box[1]+dy),'click','1')
                            time.sleep(.1)
                            check['inside_click_keeps_open']=bool(wins(name))
                        run('xdotool','key','Escape')
                        check['escape_closes']=closed(name)
                        command('close-all')
                        command('open',name)
                        wait_for(lambda: wins(name)); time.sleep(.2)
                        run('xdotool','mousemove','2558','1598','click','1')
                        check['outside_closes']=closed(name)
                        command('close-all')
                        results['checks'][f'{side}-{name}']=check
            finally: lib.XCloseDisplay(display_handle)
        (out/'results.json').write_text(json.dumps(results,indent=2)+'\n')
        print(json.dumps(results,indent=2))
    finally:
        for p in reversed(processes):
            p.terminate()
            try: p.wait(timeout=5)
            except subprocess.TimeoutExpired: p.kill(); p.wait()
        if trace_listener is not None:
            trace_path=trace_listener.getsockname()
            trace_listener.close()
            pathlib.Path(trace_path).unlink(missing_ok=True)
