'use client';

import { useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { AudiencePanel } from './audience';
import { GiftPanel, SuperChatPanel } from './records';
import { StatisticsPanel } from './statistics';

function Pane({ title, children }: { title: string; children: ReactNode }) {
  return <section className="demo-pane" aria-label={title}><header>{title}</header><div className="demo-pane-content">{children}</div></section>;
}

export function DashboardPanels({ feed }: { feed: ReactNode }) {
  const [width, setWidth] = useState(31);
  const board = useRef<HTMLDivElement>(null);
  function resize(value: number) { setWidth(Math.min(50, Math.max(19, Math.round(value)))); }
  return <div className="demo-dashboard" ref={board} style={{ '--feed-width': `${width}%` } as CSSProperties}>
    <Pane title="弹幕">{feed}</Pane>
    <div className="demo-divider" role="separator" tabIndex={0} aria-label="调整弹幕列宽" aria-orientation="vertical"
      aria-valuemin={19} aria-valuemax={50} aria-valuenow={width} aria-valuetext={`${width}%`}
      onPointerDown={e => { e.currentTarget.setPointerCapture(e.pointerId); }}
      onPointerMove={e => {
        if (!e.currentTarget.hasPointerCapture(e.pointerId) || !board.current) return;
        const r = board.current.getBoundingClientRect();
        resize((e.clientX - r.left) * 100 / r.width);
      }}
      onKeyDown={e => {
        if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); resize(width + (e.key === 'ArrowLeft' ? -2 : 2)); }
      }} />
    <div className="demo-pane-stack"><Pane title="礼物记录"><GiftPanel /></Pane><Pane title="醒目留言"><SuperChatPanel /></Pane></div>
    <div className="demo-pane-stack"><Pane title="数据统计"><StatisticsPanel /></Pane><Pane title="观众列表"><AudiencePanel /></Pane></div>
  </div>;
}
