'use client';

import { useState } from 'react';
import { Example } from './frame';

const viewers = [
  { name: '听雨', score: 820, guard: '提督' }, { name: '小满', score: 560 },
  { name: '山雀', score: 345, guard: '舰长' }, { name: '青团', score: 230 },
  { name: '林间晚风', score: 125, guard: '舰长' },
];
const crew = viewers.filter(person => person.guard);

export function AudiencePanel() {
  const [guards, setGuards] = useState(false);
  const [limit, setLimit] = useState(2);
  const list = guards ? crew.slice(0, limit) : viewers;
  return <div>
    <div className="demo-toolbar" role="group" aria-label="观众名单">
      <button type="button" aria-pressed={!guards} onClick={() => setGuards(false)}>高能榜</button>
      <button type="button" aria-pressed={guards} onClick={() => setGuards(true)}>舰长 ({crew.length})</button>
    </div>
    <ol className="demo-viewers">{list.map((person, i) => <li key={person.name}>
      <span className="demo-rank">{i + 1}</span><span className="demo-avatar" aria-hidden="true">{person.name[0]}</span>
      <b>{person.name}</b>{person.guard && <small className="demo-badge">{person.guard}</small>}
      {!guards && <span className="demo-score" aria-label={`贡献分 ${person.score}`}>{person.score}</span>}
    </li>)}</ol>
    {guards && limit < crew.length && <button type="button" className="demo-load" onClick={() => setLimit(crew.length)}>加载更多</button>}
  </div>;
}

export function AudienceDemo() {
  return <Example title="观众列表" hint="切换到「舰长」，加载名单的下一页。"><AudiencePanel /></Example>;
}
