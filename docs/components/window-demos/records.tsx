'use client';

import Link from 'next/link';
import { useEffect, useState } from 'react';
import { ChevronDown, EllipsisVertical, Filter, Search } from 'lucide-react';
import { Example, Menu } from './frame';
import { GiftCard, SuperChatCard } from './cards';
import { gifts, superChats } from './sample';

function useRecords<T extends { id: number; archived: boolean }>(initial: T[]) {
  const [rows, setRows] = useState(initial);
  return {
    rows, clear: () => setRows([]),
    remove: (id: number) => setRows(all => all.filter(row => row.id !== id)),
    archive: (id: number) => setRows(all => all.map(row => row.id === id ? { ...row, archived: !row.archived } : row)),
  };
}

function ConfirmClear({ what, cancel, clear }: { what: string; cancel: () => void; clear: () => void }) {
  return <div className="demo-confirm" role="group" aria-label="确认清空">
    <strong>清空当前房间的全部{what}？</strong><span>包括已归档的示例记录。</span>
    <button type="button" onClick={cancel}>取消</button><button className="demo-danger" type="button" onClick={clear}>确认清空</button>
  </div>;
}

export function GiftPanel() {
  const records = useRecords(gifts);
  const [filters, setFilters] = useState(false);
  const [guards, setGuards] = useState(false);
  const [archived, setArchived] = useState(false);
  const [min, setMin] = useState('');
  const [max, setMax] = useState('');
  const [deleting, setDeleting] = useState<number | null>(null);
  const [clearing, setClearing] = useState(false);
  useEffect(() => {
    if (deleting === null) return;
    const timer = window.setTimeout(() => setDeleting(null), 3000);
    return () => window.clearTimeout(timer);
  }, [deleting]);
  const visible = records.rows.filter(g => (archived || !g.archived) && (!guards || g.guard) &&
    g.total >= Number(min) && (!Number(max) || g.total <= Number(max)));
  return <div className="demo-records">
    <div className="demo-toolbar"><strong>本地记录</strong><span className="demo-count">{visible.length} 条</span>
      <button className="demo-push" type="button" aria-expanded={filters} onClick={() => setFilters(!filters)}><Filter size={14} />筛选</button>
      <Menu label="更多" trigger={<>更多<ChevronDown size={13} /></>}>
        <Link href="/window-online-gifts">查询 B 站记录</Link>
        <button type="button" onClick={() => setClearing(true)}>清空本地记录…</button>
      </Menu>
    </div>
    {filters && <div className="demo-filters">
      <label><input type="checkbox" checked={guards} onChange={e => setGuards(e.target.checked)} />仅舰长</label>
      <label><input type="checkbox" checked={archived} onChange={e => setArchived(e.target.checked)} />包含已归档</label>
      <div className="demo-amount"><span>金额（元）</span>
        <input type="number" min="0" aria-label="最低金额" placeholder="最低" value={min} onChange={e => setMin(e.target.value)} />至
        <input type="number" min="0" aria-label="最高金额" placeholder="最高" value={max} onChange={e => setMax(e.target.value)} />
      </div>
    </div>}
    {clearing && <ConfirmClear what="礼物和舰长记录" cancel={() => setClearing(false)} clear={() => { records.clear(); setClearing(false); }} />}
    <div className="demo-cards">{visible.map(gift => <GiftCard key={gift.id} gift={gift}>
      <button type="button" onClick={() => records.archive(gift.id)}>{gift.archived ? '恢复' : '归档'}</button>
      <button type="button" className={deleting === gift.id ? 'demo-danger' : undefined} onBlur={() => setDeleting(null)}
        onClick={() => { if (deleting === gift.id) { records.remove(gift.id); setDeleting(null); } else setDeleting(gift.id); }}>
        {deleting === gift.id ? '确认删除' : '删除'}
      </button>
    </GiftCard>)}</div>
    {!visible.length && <p className="demo-empty">{records.rows.length ? '没有符合条件的记录，可以调整筛选。' : '暂无本地记录。'}</p>}
  </div>;
}

export function SuperChatPanel() {
  const records = useRecords(superChats);
  const [query, setQuery] = useState('');
  const [archived, setArchived] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [notice, setNotice] = useState('');
  const needle = query.trim().toLowerCase();
  const visible = records.rows.filter(sc => (archived || !sc.archived) &&
    [sc.sender, sc.text].some(text => text.toLowerCase().includes(needle)));
  async function copy(text: string) {
    try { await navigator.clipboard.writeText(text); setNotice('留言正文已复制。'); }
    catch { setNotice('浏览器不允许复制，请选中留言正文后手动复制。'); }
  }
  return <div className="demo-records">
    <div className="demo-toolbar">
      <label className="demo-search"><Search size={15} /><input type="search" aria-label="搜索用户名或内容" placeholder="搜索用户名或内容…" value={query} onChange={e => setQuery(e.target.value)} /></label>
      <span className="demo-count">{records.rows.length} 条</span>
      <label><input type="checkbox" checked={archived} onChange={e => setArchived(e.target.checked)} />已归档</label>
      <button type="button" onClick={() => setClearing(true)}>清空</button>
    </div>
    {clearing && <ConfirmClear what="醒目留言" cancel={() => setClearing(false)} clear={() => { records.clear(); setClearing(false); }} />}
    {query && <p className="demo-note">找到 {visible.length} 条结果</p>}
    <div className="demo-cards">{visible.map(sc => <SuperChatCard key={sc.id} sc={sc}>
      <Menu label={`${sc.sender}的留言操作`} trigger={<EllipsisVertical size={16} />}>
        <button type="button" onClick={() => void copy(sc.text)}>复制留言</button>
        <button type="button" onClick={() => records.archive(sc.id)}>{sc.archived ? '恢复' : '归档'}</button>
        <button type="button" onClick={() => records.remove(sc.id)}>删除</button>
      </Menu>
    </SuperChatCard>)}</div>
    {!visible.length && <p className="demo-empty">暂无可见留言。试试清除搜索词或显示已归档留言。</p>}
    <div role="status" className="demo-notice">{notice}</div>
  </div>;
}

export function GiftDemo() {
  return <Example title="礼物记录" hint="点「筛选」只看舰长，再试试归档和恢复。"><GiftPanel /></Example>;
}
export function SuperChatDemo() {
  return <Example title="醒目留言" hint="搜「歌单」，打开命中卡片右上角的 ⋮。"><SuperChatPanel /></Example>;
}
