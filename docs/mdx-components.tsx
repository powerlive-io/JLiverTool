import defaultMdxComponents from 'fumadocs-ui/mdx';
import type { MDXComponents } from 'mdx/types';
import { LiveDemo } from '@/components/live-demo';
import { AudienceDemo } from '@/components/window-demos/audience';
import { GiftDemo, SuperChatDemo } from '@/components/window-demos/records';
import { OnlineGiftsDemo } from '@/components/window-demos/online-gifts';
import { StatisticsDemo } from '@/components/window-demos/statistics';
import { MobileDemo } from '@/components/window-demos/mobile';
import { SettingsDemo } from '@/components/window-demos/settings';

export function getMDXComponents(): MDXComponents {
  return {
    ...defaultMdxComponents,
    LiveDemo, AudienceDemo, GiftDemo, SuperChatDemo, OnlineGiftsDemo, StatisticsDemo, MobileDemo, SettingsDemo,
  };
}

export const useMDXComponents = getMDXComponents;
