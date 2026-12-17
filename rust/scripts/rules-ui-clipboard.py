"""Read only the capture's private X11 clipboard, never the host display."""
import ctypes,time
def read(ui,timeout=2):
    if ui.xserver is None or ui.xserver.poll() is not None:raise RuntimeError('Owned Xvfb is required')
    x=ctypes.CDLL('libX11.so.6');P=ctypes.c_void_p;U=ctypes.c_ulong;I=ctypes.c_int
    x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=P
    x.XDefaultRootWindow.argtypes=[P];x.XDefaultRootWindow.restype=U
    x.XCreateSimpleWindow.argtypes=[P,U,I,I,ctypes.c_uint,ctypes.c_uint,ctypes.c_uint,U,U];x.XCreateSimpleWindow.restype=U
    x.XInternAtom.argtypes=[P,ctypes.c_char_p,I];x.XInternAtom.restype=U
    x.XConvertSelection.argtypes=[P,U,U,U,U,U];x.XFlush.argtypes=[P];x.XPending.argtypes=[P];x.XNextEvent.argtypes=[P,P]
    x.XGetSelectionOwner.argtypes=[P,U];x.XGetSelectionOwner.restype=U
    x.XGetWindowProperty.argtypes=[P,U,U,ctypes.c_long,ctypes.c_long,I,U,ctypes.POINTER(U),ctypes.POINTER(I),ctypes.POINTER(U),ctypes.POINTER(U),ctypes.POINTER(P)]
    x.XFree.argtypes=[P];x.XDestroyWindow.argtypes=[P,U];x.XCloseDisplay.argtypes=[P]
    display=x.XOpenDisplay(ui.env['DISPLAY'].encode())
    if not display:raise RuntimeError('Owned X11 display did not open')
    window=0
    try:
        window=x.XCreateSimpleWindow(display,x.XDefaultRootWindow(display),0,0,1,1,0,0,0)
        selection=x.XInternAtom(display,b'CLIPBOARD',0);target=x.XInternAtom(display,b'UTF8_STRING',0);prop=x.XInternAtom(display,b'SCORIA_OWNED_RULES_CLIPBOARD',0)
        if not x.XGetSelectionOwner(display,selection):return ''
        x.XConvertSelection(display,selection,target,prop,window,0);x.XFlush(display)
        deadline=time.monotonic()+timeout;event=(ctypes.c_long*24)()
        while time.monotonic()<deadline:
            if not x.XPending(display):time.sleep(.01);continue
            x.XNextEvent(display,ctypes.byref(event))
            if ctypes.cast(ctypes.byref(event),ctypes.POINTER(I))[0]!=31:continue
            actual=U();fmt=I();count=U();after=U();data=P()
            if x.XGetWindowProperty(display,window,prop,0,65536,1,target,ctypes.byref(actual),ctypes.byref(fmt),ctypes.byref(count),ctypes.byref(after),ctypes.byref(data))!=0:return ''
            try:
                if actual.value!=target or fmt.value!=8 or after.value:return ''
                return ctypes.string_at(data,count.value).decode('utf-8') if data else ''
            finally:
                if data:x.XFree(data)
        return ''
    finally:
        if window:x.XDestroyWindow(display,window)
        x.XCloseDisplay(display)
