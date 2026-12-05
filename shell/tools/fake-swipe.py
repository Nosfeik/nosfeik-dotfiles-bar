#!/usr/bin/env python3
"""Touchpad virtual clonado del real; hace swipes de 3 dedos para probar los gestos.
Uso: fake-swipe.py left|right [left|right ...]"""
import sys, time
from evdev import InputDevice, UInput, ecodes as e

real = InputDevice('/dev/input/event9')
ui = UInput.from_device(real, name='fake-swipe-touchpad', input_props=real.input_props())
time.sleep(2.5)  # que X/libinput lo detecte
absinfo = dict(real.capabilities()[e.EV_ABS])
xi, yi = absinfo[e.ABS_MT_POSITION_X], absinfo[e.ABS_MT_POSITION_Y]
W, H = xi.max - xi.min, yi.max - yi.min
t = [0]
def syn():
    t[0] += 7000
    ui.write(e.EV_MSC, e.MSC_TIMESTAMP, t[0]); ui.syn(); time.sleep(0.007)

def swipe(direction):
    n = 3
    ys = [yi.min + H * f for f in (0.45, 0.55, 0.65)]
    x0 = xi.min + W * (0.75 if direction == 'left' else 0.25)
    dx = -W * 0.5 if direction == 'left' else W * 0.5
    steps = 40
    for s in range(steps + 1):
        x = x0 + dx * s / steps
        for i in range(n):
            ui.write(e.EV_ABS, e.ABS_MT_SLOT, i)
            if s == 0:
                ui.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, 100 + i)
            ui.write(e.EV_ABS, e.ABS_MT_POSITION_X, int(x + i * W * 0.06))
            ui.write(e.EV_ABS, e.ABS_MT_POSITION_Y, int(ys[i]))
        if s == 0:
            ui.write(e.EV_KEY, e.BTN_TOUCH, 1); ui.write(e.EV_KEY, e.BTN_TOOL_TRIPLETAP, 1)
        ui.write(e.EV_ABS, e.ABS_X, int(x)); ui.write(e.EV_ABS, e.ABS_Y, int(ys[0]))
        syn()
    for i in range(n):
        ui.write(e.EV_ABS, e.ABS_MT_SLOT, i); ui.write(e.EV_ABS, e.ABS_MT_TRACKING_ID, -1)
    ui.write(e.EV_KEY, e.BTN_TOUCH, 0); ui.write(e.EV_KEY, e.BTN_TOOL_TRIPLETAP, 0)
    syn(); time.sleep(0.8)

for d in sys.argv[1:]:
    swipe(d); print('swipe', d, flush=True)
ui.close()
