import {
  AUGMENT_RARITY,
  augmentIcon,
  augmentName,
  champIcon,
  champName,
  itemIcon,
  itemName,
  perkIcon,
  perkName,
  spellIcon,
  spellName,
  type StaticData,
} from "../lib/static";

export function Img({ src, size, title, round }: { src: string; size: number; title?: string; round?: boolean }) {
  const style = { width: size, height: size, borderRadius: round ? "50%" : 4 };
  return src ? <img src={src} title={title} alt={title ?? ""} style={style} loading="lazy" /> : <span className="empty" style={style} />;
}

export const Champ = ({ s, id, size }: { s: StaticData; id: number; size: number }) => (
  <Img src={champIcon(s, id)} size={size} title={champName(s, id)} />
);

export const Item = ({ s, id, size }: { s: StaticData; id: number; size: number }) => (
  <Img src={itemIcon(s, id)} size={size} title={itemName(s, id)} />
);

export const Spell = ({ s, id, size }: { s: StaticData; id: number; size: number }) => (
  <Img src={spellIcon(s, id)} size={size} title={spellName(s, id)} />
);

export const Perk = ({ s, id, size }: { s: StaticData; id: number; size: number }) => (
  <Img src={perkIcon(s, id)} size={size} title={perkName(s, id)} round />
);

export function Augment({ s, id, size }: { s: StaticData; id: number; size: number }) {
  const color = AUGMENT_RARITY[s.augments[id]?.rarity ?? ""] ?? "transparent";
  return (
    <span className="aug" style={{ borderColor: color }}>
      <Img src={augmentIcon(s, id)} size={size} title={augmentName(s, id)} />
    </span>
  );
}
