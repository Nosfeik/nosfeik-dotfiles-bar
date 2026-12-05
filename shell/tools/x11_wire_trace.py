"""Optional local Unix-socket X11 request proxy for bench_round2 (never used for timings).

Logs the daemon's requests while forwarding to the harness's private Unix
socket. MIT-SHM remains usable: the real server and client share the host.
"""
import json
import random
import socket
import struct
import threading
import time


def start(display, output):
    listener = socket.socket(socket.AF_UNIX)
    for _ in range(100):
        number = random.randrange(10000, 60000)
        try:
            listener.bind(f'/tmp/.X11-unix/X{number}')
            break
        except OSError:
            continue
    else:
        raise RuntimeError('could not allocate an isolated X11 proxy socket')
    listener.listen()
    log = open(output, 'w', buffering=1)
    lock = threading.Lock()
    connection_ids = iter(range(1000000))

    def connection(client):
        connection_id = next(connection_ids)
        server = socket.socket(socket.AF_UNIX)
        server.connect('/tmp/.X11-unix/X' + display.lstrip(':').split('.')[0])

        def responses():
            try:
                while data := server.recv(65536):
                    client.sendall(data)
            except OSError:
                pass
        threading.Thread(target=responses, daemon=True).start()
        pending = bytearray()
        setup = True
        order = '<'
        sequence = 0
        try:
            while data := client.recv(65536):
                # Preserve request batches: forwarding each parsed request
                # separately would create artificial compositor repaints.
                received = time.monotonic()
                server.sendall(data)
                pending.extend(data)
                while True:
                    if setup:
                        if len(pending) < 12:
                            break
                        order = '<' if pending[0] == ord('l') else '>'
                        a, b = struct.unpack_from(order + 'HH', pending, 6)
                        size = 12 + ((a+3)//4)*4 + ((b+3)//4)*4
                    else:
                        if len(pending) < 4:
                            break
                        size = struct.unpack_from(order + 'H', pending, 2)[0]*4
                        if size == 0:
                            if len(pending) < 8:
                                break
                            size = struct.unpack_from(order + 'I', pending, 4)[0]*4
                    if len(pending) < size:
                        break
                    request = bytes(pending[:size])
                    del pending[:size]
                    if not setup:
                        sequence += 1
                        record = dict(connection=connection_id, time=received, sequence=sequence,
                                      opcode=request[0], minor=request[1], bytes=size)
                        # Xvfb assigns MIT-SHM opcode 130 in this isolated harness.
                        if request[0] == 130 and request[1] == 3 and size == 40:
                            record['drawable'] = struct.unpack_from(order+'I', request, 4)[0]
                            record['source'] = list(struct.unpack_from(order+'HHHH', request, 16))
                            record['destination'] = list(struct.unpack_from(order+'hh', request, 24))
                        if request[0] == 72:
                            record['drawable'] = struct.unpack_from(order+'I', request, 4)[0]
                            record['destination_size'] = list(struct.unpack_from(order+'HHhh', request, 12))
                        if request[0] == 98:
                            n = struct.unpack_from(order+'H', request, 4)[0]
                            record['extension'] = request[8:8+n].decode()
                        with lock:
                            log.write(json.dumps(record)+'\n')
                    setup = False
        except OSError:
            pass
        finally:
            server.close()
            client.close()

    def accept():
        while True:
            try:
                client, _ = listener.accept()
            except OSError:
                return
            threading.Thread(target=connection, args=(client,), daemon=True).start()
    threading.Thread(target=accept, daemon=True).start()
    return f':{number}', listener


class DamageMonitor:
    """Observe raw XDamage rectangles on the launcher in diagnostic runs."""
    def __init__(self, display, window):
        import ctypes as C
        self.C = C
        self.x = C.CDLL('libX11.so.6')
        self.d = C.CDLL('libXdamage.so.1')
        class Rectangle(C.Structure):
            _fields_ = [('x', C.c_short), ('y', C.c_short),
                        ('width', C.c_ushort), ('height', C.c_ushort)]
        class Event(C.Structure):
            _fields_ = [('type', C.c_int), ('serial', C.c_ulong),
                        ('send_event', C.c_int), ('display', C.c_void_p),
                        ('drawable', C.c_ulong), ('damage', C.c_ulong),
                        ('level', C.c_int), ('more', C.c_int), ('timestamp', C.c_ulong),
                        ('area', Rectangle), ('geometry', Rectangle)]
        self.Event = Event
        self.x.XOpenDisplay.argtypes = [C.c_char_p]
        self.x.XOpenDisplay.restype = C.c_void_p
        self.x.XSync.argtypes = [C.c_void_p, C.c_int]
        self.x.XPending.argtypes = [C.c_void_p]
        self.x.XNextEvent.argtypes = [C.c_void_p, C.c_void_p]
        self.x.XCloseDisplay.argtypes = [C.c_void_p]
        self.d.XDamageQueryExtension.argtypes = [C.c_void_p, C.c_void_p, C.c_void_p]
        self.d.XDamageCreate.argtypes = [C.c_void_p, C.c_ulong, C.c_int]
        self.d.XDamageCreate.restype = C.c_ulong
        self.display = self.x.XOpenDisplay(display.encode())
        event, error = C.c_int(), C.c_int()
        assert self.d.XDamageQueryExtension(self.display, C.byref(event), C.byref(error))
        self.event = event.value
        self.overlay_root = None
        if window == 'overlay':
            self.composite = C.CDLL('libXcomposite.so.1')
            self.x.XDefaultRootWindow.argtypes = [C.c_void_p]
            self.x.XDefaultRootWindow.restype = C.c_ulong
            self.composite.XCompositeGetOverlayWindow.argtypes = [C.c_void_p, C.c_ulong]
            self.composite.XCompositeGetOverlayWindow.restype = C.c_ulong
            self.composite.XCompositeReleaseOverlayWindow.argtypes = [C.c_void_p, C.c_ulong]
            self.overlay_root = self.x.XDefaultRootWindow(self.display)
            window = self.composite.XCompositeGetOverlayWindow(self.display, self.overlay_root)
        self.damage = self.d.XDamageCreate(self.display, int(window), 0)
        self.read()  # Initial whole drawable notification is not typing damage.

    def read(self):
        self.x.XSync(self.display, 0)
        events = []
        while self.x.XPending(self.display):
            buf = self.C.create_string_buffer(192)  # sizeof(XEvent) on 64-bit Xlib
            self.x.XNextEvent(self.display, buf)
            event = self.Event.from_buffer(buf)
            if event.type == self.event:
                a = event.area
                events.append([a.x, a.y, a.width, a.height])
        return events

    def close(self):
        if self.overlay_root is not None:
            self.composite.XCompositeReleaseOverlayWindow(self.display, self.overlay_root)
        self.x.XCloseDisplay(self.display)
