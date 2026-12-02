import type { CSSProperties } from 'react';
import { withBasePath } from '@/lib/paths';
import type { ChatLine } from './sample';

const readings: Record<string, string> = {
  小满: 'xiǎo mǎn', 北极星: 'běi jí xīng', 晚风: 'wǎn fēng', 听雨: 'tīng yǔ', 青团: 'qīng tuán',
  山雀: 'shān què', 橘子汽水: 'jú zi qì shuǐ', 林间晚风: 'lín jiān wǎn fēng', 你: 'nǐ', 测试用户: 'cè shì yòng hù',
};

function Medal({ level, guard }: Pick<ChatLine, 'guard'> & { level: number }) {
  const color = level <= 10 ? '230 32% 50%' : level <= 20 ? '320 44% 61%' : level <= 30 ? '200 91% 61%' : '222 100% 65%';
  return <span className="native-medal" style={{ '--medal': `hsl(${color} / .6)`, '--medal-border': `hsl(${color})`, '--medal-text': `hsl(${color})` } as CSSProperties}>
    <span className="native-medal-name">{guard && <img src={withBasePath(`/showcase/guard-${guard}.webp`)} width="15" height="15" alt={guard === 3 ? '舰长' : '提督'} />}夜航</span>
    <span className="native-medal-level">{level}</span>
  </span>;
}

export function ChatRow({ line, onUser, medals = true }: { line: ChatLine; onUser?: (name: string) => void; medals?: boolean }) {
  return <div className="native-message">
    {medals && line.level && <Medal level={line.level} guard={line.guard} />}
    {onUser
      ? <button type="button" className="native-username" title={readings[line.name]} onClick={() => onUser(line.name)}>{line.name}:</button>
      : <span className="native-username">{line.name}:</span>}
    <span className="native-message-text"> {line.text}</span>
  </div>;
}
