import sys
from pathlib import Path
from tempfile import TemporaryDirectory
root = Path(__file__).resolve().parent
sys.path[:0] = [str(root/'builtin-plugins'/'qqmusic-lyrics'),str(root)]
from reader import LocalSubtitles, has_captions, snapshot
for ext, cue in [
    ('.lrc','[00:05.00][01:02.3]'),
    ('.srt','1\n00:00:01,000 --> 00:00:02,000\n'),
    ('.vtt','WEBVTT\n\n00:01.000 --> 00:02.000\n'),
    ('.ass','[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,'),
    ('.ssa','Dialogue: Marked=0,0:00:01.00,0:00:02.00,Default,,0,0,0,,')]:
    assert has_captions(cue+'你好',ext)
    assert not has_captions(cue+'<i> </i>',ext)
with TemporaryDirectory(dir=root) as tmp:
    folder=Path(tmp)
    config=folder/'config.json'
    config.write_text('{}')
    local=LocalSubtitles(config,folder)
    def play(name, player='PotPlayer'):
        file=folder/name
        file.touch()
        data=snapshot(dict(ok=True,session=dict(player='local',title=file.stem,playing=True,durationMs=36000)),True)
        return local.update(data,player,str(file))
    assert play('a.mp3')['state']=='idle'
    lyrics=folder/'b.lrc'
    lyrics.write_text('[00:01.00]Hello')
    assert play('b.flac')['state']=='ready'
    assert play('a.mp3')['state']=='idle'
    for line in ('','[ar:Demo]','[00:01.00] ','[ti:Song]\n[00:02]'):
        lyrics.write_text(line)
        assert play('b.flac','Other')['state']=='idle'
    lyrics.write_text('[00:01.00]Hi')
    assert play('b.flac')['state']=='ready'
    lyrics.unlink()
    assert play('b.flac')['state']=='idle'
    config.write_text('{')
    assert play('x.mp3')['state']=='idle'
print('Subtitle tests OK')

