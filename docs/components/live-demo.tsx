'use client';

import dynamic from 'next/dynamic';
import Link from 'next/link';
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { ChartColumn, Gift as GiftIcon, Grid2X2, Menu as MenuIcon, MessageSquare, Pin, Settings, Smartphone, Users, X } from 'lucide-react';
import { ChatRow } from './window-demos/chat';
import { GiftCard, SuperChatCard } from './window-demos/cards';
import { Example, Menu, TrafficLights } from './window-demos/frame';
import { chat, gifts, roomTitle, superChats, type ChatLine, type Gift, type SuperChat } from './window-demos/sample';

// The home page and the two guides use the same main window. Its five heavier
// panels aren't needed on the home page until a reader enters dashboard mode.
const DashboardPanels = dynamic(() => import('./window-demos/dashboard').then(m => m.DashboardPanels));
const commands = [
  { name: '/title', description: '修改直播间标题' },
  { name: '/bye', description: '关闭直播' },
  { name: '/debug', description: 'sc/gift/guard/danmu [条数] [内容]' },
];
type Mode = 'main' | 'dashboard' | 'menu';
type Message = { id: number; line: ChatLine } | { id: number; gift: Gift } | { id: number; sc: SuperChat };
const lineMessages = chat.map((line, id) => ({ line, id }));
const initialMessages: Message[] = [
  ...lineMessages.slice(0, 5), { id: chat.length, gift: gifts[2] },
  ...lineMessages.slice(5, 8), { id: chat.length + 1, sc: superChats[0] }, ...lineMessages.slice(8),
];

function MainWindow({ start }: { start: Mode }) {
  const [messages, setMessages] = useState(initialMessages);
  const nextId = useRef(initialMessages.length);
  const [input, setInput] = useState('');
  const [title, setTitle] = useState(roomTitle);
  const [live, setLive] = useState(true);
  const [pinned, setPinned] = useState(false);
  const [dashboard, setDashboard] = useState(start === 'dashboard');
  const [visitedDashboard, setVisitedDashboard] = useState(start === 'dashboard');
  const [closed, setClosed] = useState(false);
  const [user, setUser] = useState('');
  const [notice, setNotice] = useState('');
  const [dismissed, setDismissed] = useState(false);
  const [selected, setSelected] = useState(0);
  const feed = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const inputRef = useRef<HTMLInputElement>(null);
  const userDialog = useRef<HTMLDialogElement>(null);
  const commandId = useId();
  const choices = commands.filter(c => c.name.startsWith(input) && c.name !== input);
  const showCommands = !dismissed && input.startsWith('/') && choices.length > 0;

  useEffect(() => {
    if (follow.current && messages !== initialMessages) feed.current?.scrollTo({ top: feed.current.scrollHeight });
  }, [messages]);
  useEffect(() => { if (user) userDialog.current?.showModal(); }, [user]);

  function complete(name: string) {
    setInput(name + (name === '/bye' ? '' : ' ')); setSelected(0); setDismissed(true); inputRef.current?.focus();
  }
  function append(count: number, make: (id: number) => Message) {
    const batch = Array.from({ length: count }, () => make(nextId.current++));
    setMessages(previous => [...previous, ...batch].slice(-200));
  }
  function send(event: FormEvent) {
    event.preventDefault();
    const text = input.trim();
    if (!text) return;
    const [name, ...args] = text.split(/\s+/);
    if (!name.startsWith('/')) append(1, id => ({ id, line: { name: '你', text, level: 21 } }));
    else if (name === '/title' && args.length) setTitle(text.slice(6).trim());
    else if (name === '/bye' && !args.length) setLive(false);
    else if (name === '/debug' && ['danmu', 'gift', 'guard', 'sc'].includes(args[0])) {
      const [kind, ...rest] = args;
      const count = /^[+-]?\d+$/.test(rest[0] ?? '') ? Number(rest.shift()) : 1;
      if (count < 1 || count > 200) { setNotice('条数应为 1–200，命令未执行。'); return; }
      const content = rest.join(' ') || '测试内容';
      append(count, id => {
        const base = { id, sender: '测试用户', time: '21:00', archived: false };
        if (kind === 'sc') return { id, sc: { ...base, text: content, yuan: 30 } };
        if (kind === 'danmu') return { id, line: { name: base.sender, text: content, level: 20 } };
        return { id, gift: { ...base, guard: kind === 'guard', name: kind === 'guard' ? '舰长' : content, quantity: 1, total: kind === 'guard' ? 198 : 1 } };
      });
    } else { setNotice('未知或不完整的命令，没有发送为弹幕。'); return; }
    setInput(''); setNotice(''); setDismissed(false); setSelected(0);
  }
  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (e.nativeEvent.isComposing) { if (e.key === 'Enter') e.preventDefault(); return; }
    if (!showCommands) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault(); setSelected((selected + (e.key === 'ArrowDown' ? 1 : choices.length - 1)) % choices.length);
    } else if (e.key === 'Enter') {
      e.preventDefault(); complete(choices[selected].name);
    } else if (e.key === 'Escape') setDismissed(true);
  }
  function renderFeed() {
    return messages.map(message => {
      if ('gift' in message) return <GiftCard key={message.id} gift={message.gift} />;
      if ('sc' in message) return <SuperChatCard key={message.id} sc={message.sc} />;
      return <ChatRow key={message.id} line={message.line} onUser={setUser} />;
    });
  }
  if (closed) return <div className="demo-empty"><strong>演示窗口已退出</strong>
    <button className="demo-primary" type="button" onClick={() => setClosed(false)}>重新打开窗口</button></div>;
  return (
    <div className={`native-window${dashboard ? ' is-dashboard' : ''}`}>
      <header className={`native-titlebar${live ? ' is-live' : ''}`}>
        <TrafficLights /><div className="native-live-status">{live && <><strong>LIVE</strong><span>128</span></>}</div>
        <div className="native-toolbar" role="group" aria-label="主窗口工具栏">
          <button className="native-tool" type="button" title="窗口置顶" aria-label="窗口置顶" aria-pressed={pinned} onClick={() => setPinned(!pinned)}><Pin size={15} /></button>
          <button className="native-tool" type="button" title={dashboard ? '退出仪表盘模式' : '进入仪表盘模式'} aria-label={dashboard ? '退出仪表盘模式' : '进入仪表盘模式'}
            aria-pressed={dashboard} onClick={() => { setVisitedDashboard(true); setDashboard(!dashboard); }}><Grid2X2 size={15} /></button>
          {!dashboard && <><Link className="native-tool" href="/window-gifts" title="打开礼物窗口指南" aria-label="打开礼物窗口指南"><GiftIcon size={15} /></Link>
            <Link className="native-tool" href="/window-superchat" title="打开醒目留言指南" aria-label="打开醒目留言指南"><MessageSquare size={15} /></Link></>}
          <Menu label="主菜单" trigger={<MenuIcon size={16} />} initiallyOpen={start === 'menu'}>
            {dashboard ? <><button type="button" disabled><Users size={15} />观众列表</button><button type="button" disabled><ChartColumn size={15} />数据统计</button></>
              : <><Link href="/window-audience"><Users size={15} />观众列表</Link><Link href="/window-statistics"><ChartColumn size={15} />数据统计</Link></>}
            <Link href="/window-mobile"><Smartphone size={15} />手机上查看</Link>
            <Link href="/window-settings"><Settings size={15} />设置</Link>
            <button type="button" onClick={() => setClosed(true)}>退出演示</button>
          </Menu>
        </div>
      </header>
      {visitedDashboard && <div className="demo-board-host" hidden={!dashboard}><DashboardPanels feed={renderFeed()} /></div>}
      {!dashboard && <>
        <div className="native-feed" ref={feed} role="log" aria-label="模拟弹幕" onScroll={e => {
          const el = e.currentTarget; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
        }}>{renderFeed()}</div>
        <footer className="native-footer">
          <div className="native-room-status"><span>{title}</span><i title="已连接（模拟）" aria-label="已连接（模拟）" /></div>
          {notice && <div className="demo-note" role="status">{notice}</div>}
          <form className="native-composer" onSubmit={send}>
            {showCommands && <div className="native-commands" id={commandId} role="listbox" aria-label="弹幕命令">
              {choices.map((c, i) => <button type="button" role="option" id={`${commandId}-${i}`} aria-selected={selected === i} key={c.name}
                onMouseDown={e => e.preventDefault()} onClick={() => complete(c.name)}><span>{c.name}</span>{c.description}</button>)}
            </div>}
            <div className="native-input-wrap">
              <input ref={inputRef} value={input} maxLength={180} placeholder="发送弹幕，或输入 / 查看命令" aria-label="发送模拟弹幕"
                role="combobox" aria-autocomplete="list" aria-expanded={showCommands} aria-controls={showCommands ? commandId : undefined}
                aria-activedescendant={showCommands ? `${commandId}-${selected}` : undefined} autoComplete="off" onKeyDown={onKeyDown}
                onBlur={() => setDismissed(true)} onChange={e => { setInput(e.target.value); setSelected(0); setDismissed(false); setNotice(''); }} />
              {input && <button className="native-clear" type="button" aria-label="清空输入" onClick={() => { setInput(''); inputRef.current?.focus(); }}>×</button>}
            </div>
            <button className="native-send" type="submit">发送</button>
          </form>
        </footer></>}
      <dialog className="demo-user-card" ref={userDialog} aria-label="用户信息卡" onClose={() => setUser('')}>
        <div className="demo-toolbar"><span className="demo-avatar">{user[0]}</span><strong>{user}</strong>
          <button className="demo-push" type="button" aria-label="关闭信息卡" onClick={() => userDialog.current?.close()}><X size={16} /></button></div>
        <strong>发言记录</strong><ul>{messages.flatMap(m => 'line' in m && m.line.name === user ? [m] : [])
          .slice(-50).reverse().map(m => <li key={m.id}>{m.line.text}</li>)}</ul>
      </dialog>
    </div>
  );
}

export function LiveDemo({ start = 'main', home = false }: { start?: Mode; home?: boolean }) {
  const hint = start === 'menu' ? '展开主菜单，选择窗口进入对应指南。'
    : start === 'dashboard' ? '在观众面板切换榜单；宽屏下还可拖动分隔线调整列宽。'
    : '点观众名字查看发言，或在底部输入 / 试用命令。';
  return <Example ownTitlebar home={home} title={start === 'dashboard' ? '大屏模式' : '弹幕主窗口'} hint={hint}>
    <MainWindow start={start} />
  </Example>;
}
