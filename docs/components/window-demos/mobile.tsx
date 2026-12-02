'use client';

import { useState } from 'react';
import { QrCode, Smartphone, X } from 'lucide-react';
import { Example } from './frame';
import { ChatRow } from './chat';
import { GiftCard, SuperChatCard } from './cards';
import { chat, gifts, roomTitle, superChats } from './sample';

function PhoneShare() {
  const [sharing, setSharing] = useState(true);
  const [qrOpen, setQrOpen] = useState(true);
  const [tab, setTab] = useState('弹幕');
  return <div className="demo-sharing">
    <div className="demo-share-control">
      {qrOpen ? <>
        <div className="demo-toolbar"><strong>手机连接同一 Wi-Fi 后扫码</strong>
          <button className="demo-push" type="button" aria-label="关闭二维码窗口" onClick={() => setQrOpen(false)}><X size={16} /></button></div>
        <div className="demo-qr"><QrCode size={68} strokeWidth={1.5} aria-hidden="true" /><span>演示码 · 不可扫描</span></div>
        <p>关闭此窗口后，手机仍可查看弹幕。</p>
        <button type="button" onClick={() => { setSharing(false); setQrOpen(false); }}>停止分享</button>
      </> : <>
        <Smartphone size={24} /><strong>{sharing ? '二维码窗口已关闭' : '分享已停止'}</strong>
        <p>{sharing ? '手机仍可切换标签查看消息。' : '旧分享已失效，重新开启后才能查看。'}</p>
        <button type="button" onClick={() => { setQrOpen(true); setSharing(true); }}>{sharing ? '再次打开二维码窗口' : '重新开启分享'}</button>
      </>}
    </div>
    <section className="demo-phone" aria-label="手机只读面板">
      {sharing ? <>
        <div className="demo-phone-tabs" role="group" aria-label="手机标签">{['弹幕', '礼物', 'SC'].map(t =>
          <button key={t} type="button" aria-pressed={tab === t} onClick={() => setTab(t)}>{t}</button>)}</div>
        <div className="demo-phone-feed">
          {tab === '弹幕' ? <>{chat.slice(2, 6).map(line => <ChatRow key={line.name} line={line} />)}
            <GiftCard gift={gifts[2]} /><SuperChatCard sc={superChats[2]} /><ChatRow line={chat[8]} /></>
            : tab === '礼物' ? gifts.map(g => <GiftCard key={g.id} gift={g} />)
            : superChats.map(sc => <SuperChatCard key={sc.id} sc={sc} />)}
        </div>
        <div className="native-room-status"><span>{roomTitle}</span><i title="已连接（模拟）" /></div>
      </> : <p className="demo-empty" role="status">连接已中断，请重新扫码。</p>}
    </section>
  </div>;
}

export function MobileDemo() {
  return <Example title="手机上查看" hint="先关闭二维码窗口，再重新打开并停止分享，对比手机上的变化。"><PhoneShare /></Example>;
}
