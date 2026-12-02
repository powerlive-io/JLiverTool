'use client';

import { useState } from 'react';
import { CalendarDays, Search, UserRound } from 'lucide-react';
import { Example } from './frame';
import { gifts, lastStatementDay } from './sample';

// A separate statement: these are yesterday's receipts, not today's local log.
const statement = gifts.map((gift, i) => ({ ...gift, day: ['2026-11-21', '2026-11-24', lastStatementDay, lastStatementDay][i] })).reverse();

function OnlineGifts() {
  const [start, setStart] = useState('2026-11-21');
  const [end, setEnd] = useState(lastStatementDay);
  const [category, setCategory] = useState('全部分类');
  const [kind, setKind] = useState('全部类型');
  const [results, setResults] = useState<typeof statement | null>(null);
  const types = statement.filter(g => category === '全部分类' || category === (g.guard ? '大航海' : '礼物'));
  return <div className="demo-body">
    <div className="demo-heading"><div><strong>在线记录查询</strong><p>仅可查询当前登录账号收到的礼物记录</p></div>
      <span className="demo-account"><UserRound size={16} />夜航电台</span></div>
    <form className="demo-box" onChange={() => setResults(null)} onSubmit={e => {
      e.preventDefault();
      setResults(types.filter(g => (kind === '全部类型' || g.name === kind) && g.day >= start && g.day <= end));
    }}>
      <div className="demo-fields">
        <label>分类<select value={category} onChange={e => { setCategory(e.target.value); setKind('全部类型'); }}>
          {['全部分类', '礼物', '大航海'].map(c => <option key={c}>{c}</option>)}</select></label>
        <label>类型<select value={kind} onChange={e => setKind(e.target.value)}>
          <option>全部类型</option>{types.map(g => <option key={g.id}>{g.name}</option>)}</select></label>
        <label>开始日期<input type="date" required max={end || lastStatementDay} value={start} onChange={e => setStart(e.target.value)} /></label>
        <label>结束日期<input type="date" required min={start} max={lastStatementDay} value={end} onChange={e => setEnd(e.target.value)} /></label>
      </div>
      <div className="demo-toolbar">
        {['昨天', '近 7 天'].map(label => <button key={label} type="button" onClick={() => {
          setStart(label === '昨天' ? lastStatementDay : '2026-11-21'); setEnd(lastStatementDay); setResults(null);
        }}>{label}</button>)}
        <button type="submit" className="demo-primary demo-push"><Search size={14} />查询记录</button>
      </div>
    </form>
    <div className="demo-section-title">查询结果 <span className="demo-count">{results?.length ?? 0} 条</span></div>
    {results?.length ? <div className="demo-table-wrap"><table><thead><tr>{['时间', '赠送用户', '类型', '数量'].map(h => <th key={h}>{h}</th>)}</tr></thead>
      <tbody>{results.map(g => <tr key={g.id}><td>{g.day} {g.time}</td><td>{g.sender}</td><td>{g.name}</td><td>{g.quantity}</td></tr>)}</tbody></table></div>
      : <p className="demo-empty" role="status"><CalendarDays size={22} />{results ? '这段时间没有符合条件的记录。' : '选择条件后，点击「查询记录」。'}</p>}
  </div>;
}

export function OnlineGiftsDemo() {
  return <Example title="在线记录查询" hint="示例账期为 11 月 21–27 日。选「昨天」查询，再按分类缩小范围。"><OnlineGifts /></Example>;
}
