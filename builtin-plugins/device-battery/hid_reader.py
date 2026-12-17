"""Windows HID access using system libraries; battery queries only."""
import ctypes as c
from ctypes import wintypes as w
import winreg,struct,time
k=c.WinDLL('kernel32',use_last_error=True); h=c.WinDLL('hid',use_last_error=True)
k.CreateFileW.argtypes=[w.LPCWSTR,w.DWORD,w.DWORD,c.c_void_p,w.DWORD,w.DWORD,w.HANDLE];k.CreateFileW.restype=w.HANDLE
k.CloseHandle.argtypes=[w.HANDLE]
for name in ('HidD_GetFeature','HidD_SetFeature'):
 f=getattr(h,name);f.argtypes=[w.HANDLE,c.c_void_p,w.ULONG];f.restype=w.BOOLEAN
h.HidD_GetPreparsedData.argtypes=[w.HANDLE,c.POINTER(c.c_void_p)];h.HidD_GetPreparsedData.restype=w.BOOLEAN
h.HidD_FreePreparsedData.argtypes=[c.c_void_p]
h.HidP_GetCaps.argtypes=[c.c_void_p,c.c_void_p];h.HidP_GetCaps.restype=w.LONG

def paths(vid,pid):
    key=r'SYSTEM\CurrentControlSet\Control\DeviceClasses\{4d1e55b2-f16f-11cf-88cb-001111000030}'
    token=f'vid_{vid:04x}&pid_{pid:04x}'
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,key) as root:
        for i in range(winreg.QueryInfoKey(root)[0]):
            s=winreg.EnumKey(root,i)
            if token in s.lower() and s.startswith('##?#'):
                yield '\\\\?\\'+s[4:]

class Device:
    def __init__(self,path):
        self.handle=k.CreateFileW(path,0,3,None,3,0,None)
        if self.handle==c.c_void_p(-1).value:raise c.WinError(c.get_last_error())
    def close(self):k.CloseHandle(self.handle)
    def caps(self):
        ptr=c.c_void_p();data=c.create_string_buffer(64)
        if not h.HidD_GetPreparsedData(self.handle,c.byref(ptr)):raise c.WinError(c.get_last_error())
        try:
            if h.HidP_GetCaps(ptr,data)<0:raise OSError('HID capabilities unavailable')
            return struct.unpack_from('<5H',data.raw)
        finally:h.HidD_FreePreparsedData(ptr)
    def query_razer(self,command):
        request=bytearray(91);request[2]=0x1f;request[6]=2;request[7]=7;request[8]=command
        for x in request[3:89]:request[89]^=x
        buf=(c.c_ubyte*91).from_buffer_copy(request)
        if not h.HidD_SetFeature(self.handle,buf,91):raise c.WinError(c.get_last_error())
        end=time.monotonic()+.8
        while time.monotonic()<end:
            time.sleep(.06);answer=(c.c_ubyte*91)()
            if not h.HidD_GetFeature(self.handle,answer,91):raise c.WinError(c.get_last_error())
            raw=bytes(answer)[1:]
            if raw[0]==2 and raw[6:8]==bytes((7,command)):
                check=0
                for x in raw[2:88]:check^=x
                if check!=raw[88]:raise OSError('Invalid battery reply checksum')
                return raw[9]
            if raw[0] in (4,5):return None
        return None

def razer():
    errors=[]
    for pid in (0x00a5,0x00a6):
        for path in paths(0x1532,pid):
            device=None
            try:
                device=Device(path)
                if device.caps()[4]!=91:continue
                battery=device.query_razer(0x80)
                if battery is None:continue
                charging=device.query_razer(0x84)
                return {'name':'Razer Viper V2 Pro','connected':True,'battery':round(battery*100/255),'charging':None if charging is None else bool(charging),'source':'razer-hid'},errors
            except OSError as e:errors.append(str(e))
            finally:
                if device:device.close()
    return None,errors


# AKG N9 Hybrid uses the Airoha RACE transport also documented by
# HeadsetControl's Maxwell implementation. Only query D6:0C (battery).
for name in ('HidD_SetOutputReport','HidD_GetInputReport'):
    function=getattr(h,name)
    function.argtypes=[w.HANDLE,c.c_void_p,w.ULONG];function.restype=w.BOOLEAN

def race_messages(stream, packet):
    if len(packet)!=62 or packet[0]!=7 or packet[1]>59 or packet[2]!=0x80:
        return []
    stream.extend(packet[3:3+packet[1]])
    messages=[]
    while len(stream)>=4:
        if stream[0]!=5 or stream[1] not in (0x5b,0x5c,0x5d):
            del stream[0];continue
        size=int.from_bytes(stream[2:4],'little')+4
        if size>1024:
            del stream[0];continue
        if len(stream)<size:break
        messages.append(bytes(stream[:size]));del stream[:size]
    return messages

def akg_battery(message):
    if len(message)==9 and message[:8]==bytes.fromhex('05 5d 05 00 d6 0c 00 00') and message[8]<=100:
        return message[8]
    return None

def akg():
    errors=[]
    for path in paths(0x0ecb,0x20d9):
        device=None
        try:
            device=Device(path)
            if device.caps()!=(1,0xff13,62,62,0):continue
            request=(c.c_ubyte*62).from_buffer_copy(bytes.fromhex('06 07 80 05 5a 03 00 d6 0c 00')+bytes(52))
            if not h.HidD_SetOutputReport(device.handle,request,62):raise c.WinError(c.get_last_error())
            end=time.monotonic()+2.5;stream=bytearray();responsive=False
            while time.monotonic()<end:
                time.sleep(.06);answer=(c.c_ubyte*62)();answer[0]=7
                if not h.HidD_GetInputReport(device.handle,answer,62):raise c.WinError(c.get_last_error())
                raw=bytes(answer)
                responsive=responsive or (raw[0]==7 and raw[1]<=59 and raw[2]==0x80)
                for msg in race_messages(stream,raw):
                    battery=akg_battery(msg)
                    if battery is not None:
                        return {'name':'AKG N9 Hybrid','connected':True,'battery':battery,'source':'akg-usb','transport':'2.4G'},errors
                    if msg[:6]==bytes.fromhex('05 5b 03 00 d6 0c') and len(msg)==7 and msg[6]!=0:
                        return {'name':'AKG N9 Hybrid','connected':False,'battery':None,'source':'akg-usb','transport':'2.4G'},errors
            if responsive:
                # The receiver answers with empty reports while the wireless
                # headset is off. That is distinct from failed USB access.
                return {'name':'AKG N9 Hybrid','connected':False,'battery':None,'source':'akg-usb','transport':'2.4G'},errors
            errors.append('AKG receiver returned no valid reports')
        except OSError as error:
            # DeviceClasses retains unplugged paths. Their absence is a clean
            # inventory result; access and transport failures remain unknown.
            if getattr(error,'winerror',None) not in (2,3,433,1167):errors.append(str(error))
        finally:
            if device:device.close()
    return None,errors

if __name__=='__main__':
    import json
    print(json.dumps({'razer':razer(),'akg':akg()}))
