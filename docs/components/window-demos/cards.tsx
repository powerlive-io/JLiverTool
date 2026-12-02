import type { ReactNode } from 'react';
import { Gift as GiftIcon, Ship } from 'lucide-react';
import type { Gift, SuperChat } from './sample';

export function GiftCard({ gift, children }: { gift: Gift; children?: ReactNode }) {
  const Icon = gift.guard ? Ship : GiftIcon;
  return <div className={`demo-gift${gift.guard ? ' is-guard' : ''}${gift.archived ? ' is-archived' : ''}`}>
    <div className="demo-record-head"><b>{gift.sender}</b><time>{gift.time}</time>{gift.archived && <small>已归档</small>}
      {children && <span className="demo-row-actions">{children}</span>}
    </div>
    <div className="demo-gift-line"><Icon size={15} aria-hidden="true" />{gift.guard ? '开通了' : '送出'}
      <strong>{gift.name} {gift.guard ? `${gift.quantity} 月` : `×${gift.quantity}`}</strong>
      <b>{gift.total ? `¥${gift.total}` : '免费'}</b>
    </div>
  </div>;
}

export function SuperChatCard({ sc, children }: { sc: SuperChat; children?: ReactNode }) {
  return <div className={`demo-sc${sc.yuan >= 100 ? ' is-gold' : ''}${sc.archived ? ' is-archived' : ''}`}>
    <div className="demo-sc-head">
      <span className="demo-avatar" aria-hidden="true">{sc.sender[0]}</span>
      <div><div className="demo-record-head"><b>{sc.sender}</b><time>{sc.time}</time>{sc.archived && <small>已归档</small>}</div>
        <strong>{sc.yuan * 10} 电池</strong></div>
      {children}
    </div>
    <p>{sc.text}</p>
  </div>;
}
