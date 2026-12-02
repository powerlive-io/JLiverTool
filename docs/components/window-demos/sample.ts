// Fixed local fixtures also render deterministically during the static export.
export const roomTitle = '夜航电台 · 周末点歌会';
export const sessionDay = '2026-11-28';
export const lastStatementDay = '2026-11-27';

export type ChatLine = { name: string; text: string; level?: number; guard?: 2 | 3 };
export const chat: ChatLine[] = [
  { name: '小满', text: '晚上好，今天也来听歌。', level: 12 },
  { name: '北极星', text: '这个声音好温柔', level: 22, guard: 3 },
  { name: '晚风', text: '来了来了', level: 26 },
  { name: '听雨', text: '今天的歌单是大家一起选的吗？', level: 21, guard: 2 },
  { name: '青团', text: '我想点一首《晚风》', level: 8 },
  { name: '山雀', text: '耳机已经戴好了', level: 35, guard: 3 },
  { name: '橘子汽水', text: '刚好是我最喜欢的那首。', level: 6 },
  { name: '林间晚风', text: '下班路上正好赶上直播', level: 14 },
  { name: '小满', text: '这一段的吉他真好听。', level: 12 },
  { name: '听雨', text: '收藏了！', level: 21, guard: 2 },
  { name: '青团', text: '听到了，谢谢！', level: 8 },
];

export type Gift = {
  id: number; sender: string; time: string; name: string; quantity: number;
  total: number; guard?: boolean; archived: boolean;
};
export const gifts: Gift[] = [
  { id: 1, sender: '青团', time: '20:16', name: '小心心', quantity: 3, total: 3, archived: false },
  { id: 2, sender: '林间晚风', time: '20:22', name: '辣条', quantity: 5, total: 0, archived: false },
  { id: 3, sender: '听雨', time: '20:34', name: '星光棒', quantity: 2, total: 10, archived: false },
  { id: 4, sender: '山雀', time: '20:46', name: '舰长', quantity: 1, total: 198, guard: true, archived: false },
];

export type SuperChat = { id: number; sender: string; time: string; text: string; yuan: number; archived: boolean };
export const superChats: SuperChat[] = [
  { id: 1, sender: '小满', time: '20:20', text: '周五的路上听到这首歌，很喜欢这段前奏。', yuan: 30, archived: false },
  { id: 2, sender: '橘子汽水', time: '20:43', text: '想把下一首歌送给每一位晚归的朋友。', yuan: 100, archived: false },
  { id: 3, sender: '听雨', time: '20:52', text: '可以分享一下今天的歌单吗？想收藏起来。', yuan: 30, archived: false },
];
