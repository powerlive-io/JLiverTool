'use client';

import { Fragment, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { MousePointer2, RotateCcw } from 'lucide-react';
import '../live-demo.css';
import './windows.css';

export function TrafficLights() {
  return <span className="native-traffic-lights" aria-hidden="true"><i /><i /><i /></span>;
}

export function RoomStatusRow({ title, children }: { title: string; children?: ReactNode }) {
  return <div className="native-room-status">
    <i role="img" title="已连接直播间（模拟）" aria-label="已连接直播间（模拟）" /><span>{title}</span>{children}
  </div>;
}

/** Each example is a separate, resettable local session, not a connection to the app. */
export function Example({ title, hint, children, ownTitlebar = false, home = false }: {
  title: string; hint: string; children: ReactNode; ownTitlebar?: boolean; home?: boolean;
}) {
  const [session, setSession] = useState(0);
  const caption = useId();
  return (
    <figure className={`window-example not-prose${home ? ' hero-demo' : ''}`} aria-label={`${title}交互演示`}>
      <div className="demo-stage" aria-describedby={caption}>
        {!ownTitlebar && <header className="demo-titlebar"><TrafficLights />{title}</header>}
        <Fragment key={session}>{children}</Fragment>
      </div>
      <figcaption id={caption}>
        <span className="demo-local"><MousePointer2 size={14} aria-hidden="true" />本地模拟</span>
        <span className="demo-hint">{hint}</span>
        <button type="button" onClick={() => setSession(n => n + 1)}><RotateCcw size={13} aria-hidden="true" />重置演示</button>
      </figcaption>
    </figure>
  );
}

/** A disclosure with ordinary, tabbable links/buttons (not an ARIA application menu). */
export function Menu({ label, trigger, children, initiallyOpen = false }: {
  label: string; trigger: ReactNode; children: ReactNode; initiallyOpen?: boolean;
}) {
  const [open, setOpen] = useState(initiallyOpen);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const id = useId();
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) setOpen(false);
    };
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, [open]);
  return (
    <div className="demo-menu" ref={root}
      onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false); }}
      onKeyDown={e => { if (e.key === 'Escape' && open) { setOpen(false); button.current?.focus(); } }}>
      <button type="button" ref={button} aria-label={label} title={label} aria-expanded={open} aria-controls={id}
        onClick={() => setOpen(!open)}>{trigger}</button>
      {open && <div className="demo-menu-list" id={id} onClick={() => { setOpen(false); button.current?.focus(); }}>{children}</div>}
    </div>
  );
}
