'use client';

import { useState } from 'react';
import { Example } from './frame';
import { gifts, sessionDay, superChats } from './sample';

const metrics = [
  { key: 'danmu', label: '弹幕', unit: '条', color: '#8767ad' },
  { key: 'gift', label: '礼物', unit: '元', color: '#b47924' },
  { key: 'sc', label: 'SC', unit: '元', color: '#31a0c2' },
] as const;
type Metric = (typeof metrics)[number];
type Point = { time: string; danmu: number; gift: number; sc: number };
const minutes: Point[] = Array.from({ length: 60 }, (_, i) => {
  const time = `20:${String(i).padStart(2, '0')}`;
  return { time, danmu: [2, 4, 3, 6, 2, 7, 5][i % 7] + (i > 34 && i < 44 ? 8 : 0),
    gift: gifts.filter(g => g.time === time).reduce((n, g) => n + g.total, 0),
    sc: superChats.filter(sc => sc.time === time).reduce((n, sc) => n + sc.yuan, 0) };
});

function total(rows: Point[], key: Metric['key']) { return rows.reduce((n, row) => n + row[key], 0); }
function buckets(rows: Point[]): Point[] {
  const step = Math.max(1, Math.ceil(rows.length / 12));
  const points: Point[] = [];
  for (let i = 0; i < rows.length; i += step) {
    const batch = rows.slice(i, i + step);
    points.push({ time: batch[0].time, danmu: total(batch, 'danmu'), gift: total(batch, 'gift'), sc: total(batch, 'sc') });
  }
  return points;
}

function Trend({ metric, points }: { metric: Metric; points: Point[] }) {
  const [hover, setHover] = useState<number | null>(null);
  const peak = Math.max(1, ...points.map(p => p[metric.key]));
  const x = (i: number) => points.length === 1 ? 180 : 6 + i * 348 / (points.length - 1);
  const y = (p: Point) => 72 - p[metric.key] / peak * 62;
  const active = hover !== null ? points[hover] : undefined;
  return <div className="demo-trend">
    <div className="demo-chart-label"><strong>{metric.label}（{metric.unit}）</strong>
      {active && <span>{active.time} 起 · {active[metric.key]} {metric.unit}</span>}</div>
    <div className="demo-plot"><div className="demo-axis"><span>{peak}</span><span>0</span></div>
      <div className="demo-chart" onPointerMove={e => {
          const rect = e.currentTarget.getBoundingClientRect();
          setHover(Math.max(0, Math.min(points.length - 1, Math.round(((e.clientX - rect.left) / rect.width * 360 - 6) / 348 * (points.length - 1)))));
        }} onPointerLeave={() => setHover(null)}>
        <svg viewBox="0 0 360 80" preserveAspectRatio="none" role="img" aria-label={`${metric.label}趋势，分段数值见下方数据表`}>
          {[10, 41, 72].map(v => <line key={v} x1="0" y1={v} x2="360" y2={v} stroke="currentColor" opacity=".13" />)}
          <polyline fill="none" stroke={metric.color} strokeWidth="2" vectorEffect="non-scaling-stroke" points={points.map((p, i) => `${x(i)},${y(p)}`).join(' ')} />
          {active && hover !== null && <line x1={x(hover)} y1="0" x2={x(hover)} y2="80" stroke="currentColor" opacity=".5" />}
        </svg>
        {points.map((p, i) => <i key={p.time} aria-hidden="true" className="demo-chart-dot"
          style={{ left: `${x(i) / 360 * 100}%`, top: `${y(p) / 80 * 100}%`, background: metric.color }} />)}
      </div></div>
    <div className="demo-times"><span>{points[0].time}</span><span>{points.at(-1)?.time}</span></div>
  </div>;
}

export function StatisticsPanel() {
  const [custom, setCustom] = useState(false);
  const [duration, setDuration] = useState(60);
  const [from, setFrom] = useState(`${sessionDay}T20:00`);
  const [to, setTo] = useState(`${sessionDay}T21:00`);
  const [applied, setApplied] = useState([from, to]);
  const rows = custom ? minutes.filter(p => {
    const datetime = `${sessionDay}T${p.time}`;
    return datetime >= applied[0] && datetime < applied[1];
  }) : minutes.slice(-duration);
  const points = buckets(rows);
  return <div className="demo-stats">
    <div className="demo-toolbar"><strong>统计区间</strong>
      <button type="button" aria-pressed={!custom} onClick={() => setCustom(false)}>预设</button>
      <button type="button" aria-pressed={custom} onClick={() => setCustom(true)}>自定义</button>
    </div>
    {custom ? <form className="demo-fields" onSubmit={e => { e.preventDefault(); setApplied([from, to]); }}>
      <label>开始<input type="datetime-local" required value={from} onChange={e => setFrom(e.target.value)} /></label>
      <label>结束<input type="datetime-local" required value={to} onChange={e => setTo(e.target.value)} /></label>
      <button type="submit" className="demo-primary" disabled={!from || !to || to <= from}>应用</button>
      {to && from && to <= from && <small>结束时间须晚于开始时间。</small>}
    </form> : <div className="demo-toolbar" aria-label="预设时长">
      {[5, 10, 30, 60].map(n => <button type="button" key={n} aria-pressed={duration === n} onClick={() => setDuration(n)}>{n === 60 ? '1小时' : `${n}分钟`}</button>)}
    </div>}
    <dl className="demo-totals">{metrics.map(m => <div key={m.key}><dt>{m.label}</dt><dd>{m.unit === '元' ? `¥${total(rows, m.key).toFixed(2)}` : total(rows, m.key)}</dd></div>)}</dl>
    {points.length ? <>
      {metrics.map(m => <Trend key={m.key} metric={m} points={points} />)}
      <details className="demo-values"><summary>查看分段数据</summary>
        <table><thead><tr><th>时段起点</th>{metrics.map(m => <th key={m.key}>{m.label}（{m.unit}）</th>)}</tr></thead>
          <tbody>{points.map(p => <tr key={p.time}><td>{p.time}</td>{metrics.map(m => <td key={m.key}>{p[m.key]}</td>)}</tr>)}</tbody></table>
      </details>
    </> : <p className="demo-empty">该时段没有示例记录。</p>}
  </div>;
}

export function StatisticsDemo() {
  return <Example title="数据统计" hint="示例直播为 11 月 28 日 20:00–21:00。切换区间，比较汇总和趋势。"><StatisticsPanel /></Example>;
}
