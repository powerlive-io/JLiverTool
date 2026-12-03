'use client';

import Link from 'next/link';
import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { AudioLines, Blocks, Check, Info, Mic, MicOff, Palette, PanelTop, Settings, SlidersHorizontal } from 'lucide-react';
import { Example, RoomStatusRow } from './frame';
import { ChatRow } from './chat';
import { GiftCard } from './cards';
import { chat, gifts, roomTitle } from './sample';

const sections = [
  ['基础设置', Settings], ['窗口设置', PanelTop], ['外观设置', Palette], ['TTS 设置', AudioLines],
  ['OBS 设置', Mic], ['插件管理', Blocks], ['高级设置', SlidersHorizontal], ['关于', Info],
] as const;
const themes = [
  { name: 'Dracula', bg: '#191a21', text: '#eaece9', accent: '#b897eb' },
  { name: '浅色', bg: '#fff', text: '#243141', accent: '#285b91' },
  { name: '海盐', bg: '#eaf4f3', text: '#223638', accent: '#25665e' },
  { name: '樱雾', bg: '#fcf0f5', text: '#402c38', accent: '#923d68' },
];

function Toggle({ label, checked, change }: { label: string; checked: boolean; change: (v: boolean) => void }) {
  return <label className="demo-switch">{label}<input type="checkbox" role="switch" checked={checked} onChange={e => change(e.target.checked)} /></label>;
}

function AccountPanel() {
  const [room, setRoom] = useState('100001');
  const [draft, setDraft] = useState(room);
  const [title, setTitle] = useState(roomTitle);
  const [savedTitle, setSavedTitle] = useState(roomTitle);
  return <>
    <div className="demo-box"><strong>账号设置</strong><p className="demo-account"><span className="demo-avatar">夜</span>夜航电台 · 示例房主</p></div>
    <div className="demo-box"><strong>直播间设置</strong>
      <form className="demo-fields" onSubmit={e => { e.preventDefault(); setRoom(draft); }}>
        <label>房间号<input required inputMode="numeric" pattern="[0-9]+" value={draft} onChange={e => setDraft(e.target.value)} /></label>
        <button className="demo-primary" type="submit">确认</button>
      </form>
      <p>当前房间：{room}。试试在自己的 100001 房间和其他房间之间切换。</p>
      {room === '100001' ? <form className="demo-fields" onSubmit={e => { e.preventDefault(); if (title.trim()) setSavedTitle(title.trim()); }}>
        <label>直播间标题<input required value={title} onChange={e => setTitle(e.target.value)} /></label><button type="submit">更新</button>
        <p role="status">当前标题：{savedTitle}</p>
      </form> : <p>当前账号不是该房间的房主，不能修改直播标题。</p>}
    </div>
  </>;
}

function VoicePanel({ active }: { active: boolean }) {
  const [source, setSource] = useState('系统');
  const [volume, setVolume] = useState(80);
  const [enabled, setEnabled] = useState<string[]>([]);
  const [notice, setNotice] = useState('');
  const utterance = useRef<SpeechSynthesisUtterance | null>(null);
  useEffect(() => () => {
    if (utterance.current) { utterance.current = null; window.speechSynthesis.cancel(); }
  }, [active, source]);
  function testVoice() {
    const text = '这里是夜航电台，欢迎来到直播间。';
    const synth = window.speechSynthesis;
    const voice = source === '系统' && synth?.getVoices().find(v => v.localService && v.lang.startsWith('zh'));
    if (!voice) {
      setNotice(`${source === '系统' ? '浏览器没有可用的本地中文语音。' : '演示不会调用云端服务。'}试听文稿：${text}`); return;
    }
    if (utterance.current) synth.cancel();
    const speech = new SpeechSynthesisUtterance(text);
    speech.voice = voice; speech.volume = volume / 100; utterance.current = speech;
    const finish = (message: string) => { if (utterance.current === speech) { utterance.current = null; setNotice(message); } };
    speech.onend = () => finish('本机试听已结束。');
    speech.onerror = () => finish(`无法播放，试听文稿：${text}`);
    setNotice(`本机试听：${text}`); synth.speak(speech);
  }
  return <>
    <div className="demo-box"><strong>TTS 配置</strong>
      <label className="demo-slider">TTS 音量 <output>{volume}%</output><input type="range" min="0" max="100" value={volume} onChange={e => setVolume(+e.target.value)} /></label>
      <div className="demo-fields"><label>声源<select value={source} onChange={e => { setSource(e.target.value); setNotice(''); }}>
        {['系统', '阿里云', '火山引擎', 'OpenRouter'].map(s => <option key={s}>{s}</option>)}
      </select></label></div>
      {source !== '系统' && <p>实际应用需配置 {source} 的 API Key；请勿在文档中输入密钥。</p>}
      <button className="demo-primary" type="button" onClick={testVoice}>测试 TTS</button>
      <p role="status">{notice}</p>
    </div>
    <div className="demo-box"><strong>语音合成</strong>
      {['弹幕语音', '礼物语音', '醒目留言语音'].map(name => <Toggle key={name} label={name} checked={enabled.includes(name)}
        change={on => setEnabled(old => on ? [...old, name] : old.filter(n => n !== name))} />)}
    </div>
  </>;
}

function ObsPanel() {
  const [connected, setConnected] = useState(false);
  const [source, setSource] = useState('');
  const [muted, setMuted] = useState<Record<string, boolean>>({});
  const Icon = muted[source] ? MicOff : Mic;
  return <div className="demo-box"><strong>连接 OBS Studio</strong>
    <p>这里只演示操作，不连接真实 OBS，也不需要输入密码。</p>
    <button type="button" onClick={() => setConnected(!connected)}>{connected ? '断开连接' : '连接示例 OBS'}</button>
    {connected && <div className="demo-fields"><label>麦克风源<select value={source} onChange={e => setSource(e.target.value)}>
      <option value="">选择 OBS 音频源</option><option>USB 麦克风</option><option>桌面音频</option>
    </select></label></div>}
    {connected && source && <RoomStatusRow title={roomTitle}>
      <button className="native-tool" type="button" aria-pressed={!!muted[source]} aria-label={`静音 OBS 麦克风：${source}`}
        title={`${muted[source] ? '取消静音' : '静音'}：${source}`} onClick={() => setMuted({ ...muted, [source]: !muted[source] })}>
        <Icon size={16} /></button></RoomStatusRow>}
  </div>;
}

const pluginURL = 'https://github.com/powerlive-io/JLiverTool/tree/master/plugins/wordcloud';
function PluginPanel() {
  const [url, setURL] = useState(pluginURL);
  const [installed, setInstalled] = useState(false);
  const [open, setOpen] = useState(false);
  const [notice, setNotice] = useState('');
  return <>
    <div className="demo-box"><strong>从 GitHub 导入插件</strong>
      <form className="demo-fields" onSubmit={e => { e.preventDefault();
        if (url.trim() !== pluginURL) { setNotice('此演示仅支持预填的弹幕词云示例链接。'); return; }
        setNotice(installed ? '弹幕词云已在列表中。' : '已导入示例插件，没有下载任何文件。'); setInstalled(true);
      }}><label>GitHub 插件目录链接<input type="url" required value={url} onChange={e => setURL(e.target.value)} /></label><button type="submit">导入</button></form>
      <p role="status">{notice}</p></div>
    <div className="demo-box"><strong>已安装插件</strong>
      {installed ? <><div className="demo-toolbar"><b>弹幕词云</b>
        <button className="demo-push" type="button" onClick={() => setOpen(!open)}>{open ? '关闭预览' : '打开'}</button>
        <button type="button" onClick={() => { setInstalled(false); setOpen(false); setNotice('示例插件已删除。'); }}>删除</button></div>
        {open && <div className="demo-wordcloud" aria-label="弹幕词云示例"><strong>晚风</strong><span>听歌</span><b>好听</b><span>晚上好</span></div>}
      </> : <p>暂无已安装的插件。点上方「导入」试试。</p>}
    </div>
  </>;
}

function SettingsWindow() {
  const [tab, setTab] = useState<string>('外观设置');
  const [theme, setTheme] = useState(themes[0]);
  const [medals, setMedals] = useState(true);
  const [showGifts, setShowGifts] = useState(true);
  const [lite, setLite] = useState(false);
  const [font, setFont] = useState(14);
  const [opacity, setOpacity] = useState(100);
  const [max, setMax] = useState(200);
  return <div className="demo-settings">
    <div className="demo-settings-nav" role="group" aria-label="设置分类">{sections.map(([label, Icon]) =>
      <button key={label} type="button" aria-pressed={tab === label} onClick={() => setTab(label)}><Icon size={16} />{label}</button>)}</div>
    <div className="demo-settings-body">
      <div hidden={tab !== '基础设置'}><AccountPanel /></div>
      {tab === '窗口设置' && <div className="demo-box"><strong>弹幕窗口设置</strong>
        <Toggle label="精简模式" checked={lite} change={setLite} /><Toggle label="勋章显示" checked={medals} change={setMedals} />
        <Toggle label="礼物显示" checked={showGifts} change={setShowGifts} /></div>}
      {tab === '外观设置' && <div className="demo-box"><strong>主题</strong>
        <div className="demo-themes">{themes.map(t => <button key={t.name} type="button" aria-pressed={t.name === theme.name}
          onClick={() => setTheme(t)} style={{ background: t.bg, color: t.text }}>
          <span className="demo-swatch" style={{ color: t.accent }} aria-hidden="true"><i /><i /></span>
          {t.name}{t.name === theme.name && <Check size={13} />}</button>)}</div>
        <label className="demo-slider">字体大小 <output>{font}px</output><input type="range" min="8" max="64" value={font} onChange={e => setFont(+e.target.value)} /></label>
        <label className="demo-slider">透明度 <output>{opacity}%</output><input type="range" min="0" max="100" value={opacity} onChange={e => setOpacity(+e.target.value)} /></label>
      </div>}
      {(tab === '窗口设置' || tab === '外观设置') && <><div className="demo-section-title">弹幕窗口预览</div>
        <div className="demo-settings-preview" style={{ background: theme.bg, color: theme.text, '--native-accent': theme.accent, fontSize: font, opacity: opacity / 100 } as CSSProperties}>
          <ChatRow line={chat[0]} medals={medals} /><ChatRow line={chat[2]} medals={medals} />
          {showGifts && <GiftCard gift={gifts[2]} />}
          {!lite && <div className="demo-preview-composer">发送弹幕，或输入 / 查看命令</div>}
        </div></>}
      <div hidden={tab !== 'TTS 设置'}><VoicePanel active={tab === 'TTS 设置'} /></div>
      <div hidden={tab !== 'OBS 设置'}><ObsPanel /></div>
      <div hidden={tab !== '插件管理'}><PluginPanel /></div>
      {tab === '高级设置' && <div className="demo-box"><strong>弹幕数量限制</strong>
        <div className="demo-toolbar" role="group" aria-label="主窗口最大弹幕数">{[50, 100, 200, 500, 1000].map(n =>
          <button type="button" key={n} aria-pressed={n === max} onClick={() => setMax(n)}>{n}</button>)}</div>
        <p>本页不会访问或清除桌面应用的记录。</p></div>}
      {tab === '关于' && <div className="demo-box"><strong>JLiverTool</strong><p>Bilibili 直播弹幕工具</p>
        <Link href="/setup#软件更新">了解如何检查更新</Link></div>}
    </div>
  </div>;
}

export function SettingsDemo() {
  return <Example title="设置" hint="换一个主题，在「窗口设置」里隐藏礼物，观察弹幕预览。"><SettingsWindow /></Example>;
}
