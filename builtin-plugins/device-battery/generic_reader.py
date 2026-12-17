"""Additional HID readers. Protocol references and validation status: SUPPORTED.md."""
import time
from dataclasses import dataclass
import hid_win as hw
import darkrim_proto as darkrim

@dataclass(frozen=True)
class Protocol:
    name: str
    vid: int
    page: int
    rid: int
    payload: bytes
    size: int
    offset: int
    output: bool = False
    scale: int = 1
    expect: tuple = ()
    pid: int | None = None

PROTOCOLS = (
    Protocol('ATK / VXE',0x373b,0xff05,8,bytes.fromhex('7d720200010701'),64,7,True,expect=((1,0x72),(5,7))),
    Protocol('ATK',0x373b,0xff02,8,bytes([4])+bytes(14)+bytes([0x49]),17,6,True),
    Protocol('VXE / VGN',0x3554,0xff02,8,bytes([4])+bytes(14)+bytes([0x49]),17,6,True),
    Protocol('Endgame Gear',0x3367,0xff01,0xa1,bytes([0xb4]),64,16,expect=((1,1),)),
    Protocol('VAXEE / ZYGEN',0x3057,0xff05,0x0e,bytes.fromhex('a50b0101'),64,5,scale=5),
    Protocol('Nordic nRF',0x1915,0xffa0,5,bytes.fromhex('15000001'),32,9),
)

def parse_vendor(spec, report):
    if len(report) != spec.size or report[0] != spec.rid:
        return None
    if any(report[i] != v for i,v in spec.expect):
        return None
    # An echoed request is not a device reply.
    request = (bytes([spec.rid])+spec.payload).ljust(spec.size,b'\0')[:spec.size]
    if report == request:
        return None
    value = report[spec.offset]*spec.scale
    return value if 0 <= value <= 100 else None

def vendor(iface, deadline):
    for spec in PROTOCOLS:
        if (iface.vid,iface.usage_page) != (spec.vid,spec.page) or spec.pid is not None and iface.pid != spec.pid:
            continue
        if (iface.output_len if spec.output else iface.feature_len) != spec.size or iface.reserved:
            continue
        request=(bytes([spec.rid])+spec.payload).ljust(spec.size,b'\0')[:spec.size]
        with hw.HidDevice(iface.path,write=True) as dev:
            for attempt in range(2):
                if time.monotonic() >= deadline: break
                if spec.output:
                    dev.drain(); dev.write_output(request)
                    until=min(deadline,time.monotonic()+.4)
                    while time.monotonic()<until:
                        reply=dev.read_input(timeout_ms=80)
                        if reply:
                            value=parse_vendor(spec,reply)
                            if value is not None: return value,spec.name
                else:
                    dev.set_feature_report(request); time.sleep(.12 if iface.vid!=0x3367 else .35)
                    value=parse_vendor(spec,dev.get_feature_report(spec.rid,spec.size))
                    if value is not None: return value,spec.name
    return None

def standard(iface):
    if not iface.feature_len or not iface.num_feature_value_caps:
        return None
    with hw.HidDevice(iface.path) as dev:
        for cap in dev.value_caps(hw.HidP_Feature):
            if cap.IsRange: continue
            if (cap.UsagePage,cap.u.NotRange.Usage) not in {(6,0x20),(0xd,0x3b)}: continue
            raw=dev.get_feature_report(cap.ReportID)
            value=dev.usage_value(hw.HidP_Feature,raw,cap)
            if value is None or cap.LogicalMin!=0 or cap.LogicalMax<=0 or not 0<=value<=cap.LogicalMax: continue
            return round(value*100/cap.LogicalMax),'standard-hid'
    return None

def hidpp_call(dev, index, feature, function, params=b''):
    header=bytes([0x11,index,feature,(function<<4)|1])
    dev.write_output((header+params).ljust(20,b'\0'))
    end=time.monotonic()+.16
    while time.monotonic()<end:
        reply=dev.read_input(timeout_ms=50)
        if not reply: continue
        if len(reply)>=7 and reply[0] in (0x10,0x11) and reply[1:4]==header[1:4]: return reply
    return None

def logitech(iface, deadline):
    if iface.vid!=0x046d or iface.usage_page!=0xff00 or iface.output_len!=20 or iface.reserved:
        return []
    # The G304 can miss a whole scan after a timeout at 0xff. Query the
    # paired slot first and retry just that slot once on a fresh handle.
    if iface.pid==0xc53f:
        devices=logitech_slots(iface,deadline,(1,0xff,2,3,4,5,6))
        if not devices and time.monotonic()<deadline:
            return logitech_slots(iface,deadline,(1,))
        return devices
    return logitech_slots(iface,deadline,(0xff,1,2,3,4,5,6))

def logitech_slots(iface, deadline, slots):
    results=[]
    with hw.HidDevice(iface.path,write=True) as dev:
        dev.drain()
        for index in slots:
            if time.monotonic()>=deadline: break
            for feature,function in ((0x1000,0),(0x1004,1)):
                root=hidpp_call(dev,index,0,0,feature.to_bytes(2,'big'))
                if not root or root[4]==0: continue
                reply=hidpp_call(dev,index,root[4],function)
                if not reply or not 1<=reply[4]<=100: continue
                status=reply[6]
                if status not in range(8): continue
                charging=True if status in (1,2,4) else False if status in (0,3) else None
                name=iface.product or 'Logitech'
                # Resolve the paired device name rather than naming every slot after its receiver.
                name_feature=hidpp_call(dev,index,0,0,b'\x00\x05')
                if name_feature and name_feature[4]:
                    fi=name_feature[4]; length=hidpp_call(dev,index,fi,0)
                    if length and 0<length[4]<=80:
                        text=bytearray()
                        while len(text)<length[4] and time.monotonic()<deadline:
                            part=hidpp_call(dev,index,fi,1,bytes([len(text)]))
                            if not part or len(part)<=4: break
                            text.extend(part[4:])
                        if len(text)>=length[4]: name=bytes(text[:length[4]]).decode('utf-8',errors='replace')
                results.append((index,name,reply[4],charging))
                break
    return results

def kind(items,name):
    if any((i.usage_page,i.usage)==(1,6) for i in items) or 'keyboard' in name.lower(): return 'keyboard'
    if any((i.usage_page,i.usage)==(1,2) for i in items) or any(x in name.lower() for x in ('mouse','viper','vgn','vxe','atk','mx master')): return 'mouse'
    if any((i.usage_page,i.usage) in ((1,4),(1,5)) for i in items): return 'gamepad'
    return 'battery'

def read_all(interfaces=None):
    groups={}; result=[]; errors=[]
    for item in (hw.enumerate_hid() if interfaces is None else interfaces):
        # Dedicated, locally verified readers own these devices.
        if (item.vid,item.pid) in ((0x1532,0x00a5),(0x1532,0x00a6),(0x0ecb,0x20d9)): continue
        groups.setdefault(item.group,[]).append(item)
    deadline=time.monotonic()+12
    for group,items in groups.items():
        if time.monotonic()>=deadline:
            errors.append('扩展设备读取达到本轮时间上限'); break
        name=hw.pick_device_name(items); device_kind=kind(items,name)
        for iface in sorted(items,key=lambda i:not i.is_vendor_page):
            if iface.error: continue
            try:
                if iface.vid==0x046d:
                    paired=logitech(iface,deadline)
                    if paired:
                        for index,title,level,charging in paired:
                            result.append({'id':group+':'+str(index),'name':title,'kind':kind([],title) if title!=name else device_kind,'connected':True,'battery':level,'charging':charging,'source':'logitech-hidpp','transport':'2.4G'})
                        break
                if (iface.vid,iface.pid,iface.usage_page,iface.output_len)==(0x3654,0x6901,0xff02,65):
                    value,error=darkrim.read_battery_only(iface)
                    if value is not None:
                        reading=(value,'darkrim-hid'); device_kind='headphones'
                    else:
                        if error: errors.append('DARKRIM: '+error)
                        continue
                else:
                    reading=standard(iface) or vendor(iface,deadline)
                if reading is not None:
                    value,source=reading
                    result.append({'id':group,'name':name,'kind':device_kind,'connected':True,'battery':value,'charging':None,'source':source,'transport':'无线'})
                    break
            except (OSError,ValueError) as error:
                errors.append(f'{iface.vid_pid}: {error}')
    return result,errors

if __name__=='__main__':
    import json,sys
    interfaces=hw.enumerate_hid()
    devices,errors=read_all(interfaces)
    # A paired mouse can sleep through a battery query while its USB receiver is present.
    receivers=sorted({i.group for i in interfaces if i.vid==0x046d})
    report={'devices':devices,'errors':errors,'receivers':receivers}
    if '--diagnose' in sys.argv:
        report['interfaces']=[{'vid':f'{i.vid:04X}','pid':f'{i.pid:04X}','usage':f'{i.usage_page:04X}:{i.usage:04X}','input':i.input_len,'output':i.output_len,'feature':i.feature_len,'product':i.product,'error':i.error} for i in interfaces]
    print(json.dumps(report,ensure_ascii=True))
