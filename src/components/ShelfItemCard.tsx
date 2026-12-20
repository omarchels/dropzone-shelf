import { useRef, type MouseEvent, type PointerEvent } from 'react';
import { motion } from 'framer-motion';
import {
  Copy,
  File,
  FileArchive,
  FileText,
  Folder,
  FolderOpen,
  GripVertical,
  ImageIcon,
  Type,
  X,
} from './Icons';
import { ICON_BUTTON_HOVER, ICON_BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';
import type { ShelfItem } from '../types/shelf';

interface ShelfItemCardProps {
  item: ShelfItem;
  selected: boolean;
  isDragging: boolean;
  isProcessing?: boolean;
  onSelect: (id: string, e: MouseEvent) => void;
  onStartDrag: (id: string) => void;
  onRemove: (id: string) => void;
  onOpenLocation: (path: string) => void;
  onCopySnippet: (text: string) => void;
}

const DRAG_THRESHOLD_PX = 6;

function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 Б';
  const units = ['Б', 'КБ', 'МБ', 'ГБ'];
  const exp = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / Math.pow(1024, exp);
  return `${exp === 0 ? value : value.toFixed(1)} ${units[exp]}`;
}

function getFormatBadge(item: ShelfItem): { label: string; className: string } {
  const ext = item.extension?.toLowerCase();

  if (item.kind === 'directory') {
    return {
      label: 'DIR',
      className: 'bg-amber-500/20 text-amber-200 border-amber-300/30',
    };
  }
  if (item.kind === 'pdf') {
    return {
      label: 'PDF',
      className: 'bg-rose-500/20 text-rose-200 border-rose-400/30',
    };
  }
  if (item.kind === 'image') {
    return {
      label: ext === 'webp' ? 'WEBP' : ext === 'png' ? 'PNG' : ext === 'jpg' || ext === 'jpeg' ? 'JPG' : 'IMG',
      className: 'bg-amber-400/18 text-amber-100 border-amber-300/30',
    };
  }
  if (item.kind === 'archive') {
    return {
      label: ext ? ext.toUpperCase().slice(0, 4) : 'ZIP',
      className: 'bg-violet-500/20 text-violet-200 border-violet-400/30',
    };
  }
  if (item.kind === 'textSnippet') {
    return {
      label: 'TXT',
      className: 'bg-sky-500/20 text-sky-200 border-sky-400/30',
    };
  }
  if (ext === 'docx' || ext === 'doc') {
    return {
      label: ext.toUpperCase(),
      className: 'bg-blue-500/20 text-blue-200 border-blue-400/30',
    };
  }
  if (ext === 'pptx' || ext === 'ppt') {
    return {
      label: ext.toUpperCase(),
      className: 'bg-orange-500/20 text-orange-200 border-orange-400/30',
    };
  }
  return {
    label: ext ? ext.toUpperCase().slice(0, 4) : 'FILE',
    className: 'bg-white/10 text-white/80 border-white/15',
  };
}

function renderIcon(item: ShelfItem) {
  if (item.kind === 'image' && item.thumbnailDataUrl) {
    return (
      <div className="relative w-11 h-11 rounded-xl overflow-hidden border border-white/15 bg-black/35 shrink-0 shadow-[inset_0_1px_0_rgba(255,255,255,0.16)]">
        <img
          src={item.thumbnailDataUrl}
          alt={item.name}
          className="w-full h-full object-cover pointer-events-none"
        />
      </div>
    );
  }

  const baseBox =
    'w-11 h-11 rounded-xl flex items-center justify-center shrink-0 border shadow-[inset_0_1px_0_rgba(255,255,255,0.12)]';

  switch (item.kind) {
    case 'directory':
      return (
        <div className={`${baseBox} bg-amber-500/18 border-amber-300/28 text-amber-200`}>
          <Folder className="w-5 h-5" />
        </div>
      );
    case 'image':
      return (
        <div className={`${baseBox} bg-amber-400/16 border-amber-300/28 text-amber-200`}>
          <ImageIcon className="w-5 h-5" />
        </div>
      );
    case 'pdf':
      return (
        <div className={`${baseBox} bg-rose-500/16 border-rose-400/25 text-rose-200`}>
          <FileText className="w-5 h-5" />
        </div>
      );
    case 'archive':
      return (
        <div className={`${baseBox} bg-violet-500/16 border-violet-400/25 text-violet-200`}>
          <FileArchive className="w-5 h-5" />
        </div>
      );
    case 'textSnippet':
      return (
        <div className={`${baseBox} bg-sky-500/16 border-sky-400/25 text-sky-200`}>
          <Type className="w-5 h-5" />
        </div>
      );
    default:
      return (
        <div className={`${baseBox} bg-white/[0.08] border-white/15 text-white/80`}>
          <File className="w-5 h-5" />
        </div>
      );
  }
}

export function ShelfItemCard({
  item,
  selected,
  isDragging,
  isProcessing = false,
  onSelect,
  onStartDrag,
  onRemove,
  onOpenLocation,
  onCopySnippet,
}: ShelfItemCardProps) {
  const suppressClickRef = useRef(false);
  const badge = getFormatBadge(item);

  const handlePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button')) return;

    const startX = e.clientX;
    const startY = e.clientY;

    const cleanup = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onEnd);
      window.removeEventListener('pointercancel', onEnd);
    };

    const onMove = (moveEvent: globalThis.PointerEvent) => {
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;
      if (Math.hypot(dx, dy) >= DRAG_THRESHOLD_PX) {
        cleanup();
        suppressClickRef.current = true;
        window.setTimeout(() => {
          suppressClickRef.current = false;
        }, 250);
        onStartDrag(item.id);
      }
    };

    const onEnd = () => {
      cleanup();
    };

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onEnd);
    window.addEventListener('pointercancel', onEnd);
  };

  return (
    <motion.div
      layout
      initial={{ opacity: 0, y: -14, scale: 0.95 }}
      animate={{
        opacity: isDragging ? 0.48 : 1,
        y: 0,
        scale: isDragging ? 0.98 : 1,
      }}
      exit={{
        opacity: 0,
        scale: 0.92,
        y: -8,
        transition: { duration: 0.16 },
      }}
      transition={SPRING_PHYSICS}
      onPointerDown={handlePointerDown}
      onClick={(e) => {
        e.stopPropagation();
        if (suppressClickRef.current) return;
        onSelect(item.id, e);
      }}
      className={`group relative overflow-hidden flex items-center gap-2.5 p-2 rounded-2xl border transition-colors cursor-grab active:cursor-grabbing ${
        selected
          ? 'bg-amber-400/20 backdrop-blur-md border-amber-200/45 shadow-[0_0_0_1px_rgba(245,158,11,0.22),inset_0_1px_1px_rgba(254,243,199,0.42)]'
          : 'bg-white/[0.08] hover:bg-white/[0.14] backdrop-blur-md border-white/15 shadow-[inset_0_1px_0_rgba(255,255,255,0.20)]'
      }`}
    >
      <GripVertical className="w-3.5 h-3.5 text-white/22 group-hover:text-amber-200/60 shrink-0 -ml-0.5 transition-colors" />

      {renderIcon(item)}

      <div className="min-w-0 flex-1">
        <p className="text-[12.5px] font-medium text-white/95 truncate leading-snug drop-shadow-[0_1px_2px_rgba(0,0,0,0.35)]">
          {item.name}
        </p>

        <div className="flex items-center gap-1.5 mt-1 min-w-0">
          <span
            className={`px-1.5 py-[1px] rounded border text-[9px] font-bold tracking-wider leading-tight shrink-0 ${badge.className}`}
          >
            {badge.label}
          </span>
          <span className="text-[10.5px] text-amber-50/62 tabular-nums truncate">
            {item.kind === 'directory'
              ? 'Папка'
              : item.kind === 'textSnippet' && item.textPreview
                ? item.textPreview
                : formatBytes(item.sizeBytes)}
          </span>
          {item.isTemp && (
            <span className="px-1 py-[0.5px] rounded bg-amber-500/15 border border-amber-300/20 text-[9px] text-amber-200/85 shrink-0">
              врем.
            </span>
          )}
        </div>
      </div>

      <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition-opacity shrink-0">
        {item.kind === 'textSnippet' && item.fullText && (
          <motion.button
            type="button"
            whileHover={ICON_BUTTON_HOVER}
            whileTap={ICON_BUTTON_TAP}
            transition={SPRING_PHYSICS}
            title="Копировать текст"
            onClick={(e) => {
              e.stopPropagation();
              onCopySnippet(item.fullText!);
            }}
            className="p-1.5 rounded-lg text-white/60 hover:text-amber-100 hover:bg-amber-500/18 transition-colors cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5" />
          </motion.button>
        )}

        {item.path && (
          <motion.button
            type="button"
            whileHover={ICON_BUTTON_HOVER}
            whileTap={ICON_BUTTON_TAP}
            transition={SPRING_PHYSICS}
            title="Показать в Проводнике"
            onClick={(e) => {
              e.stopPropagation();
              onOpenLocation(item.path!);
            }}
            className="p-1.5 rounded-lg text-white/60 hover:text-amber-100 hover:bg-amber-500/18 transition-colors cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5" />
          </motion.button>
        )}

        <motion.button
          type="button"
          whileHover={ICON_BUTTON_HOVER}
          whileTap={ICON_BUTTON_TAP}
          transition={SPRING_PHYSICS}
          title="Убрать с полки"
          onClick={(e) => {
            e.stopPropagation();
            onRemove(item.id);
          }}
          className="p-1.5 rounded-lg text-white/60 hover:text-rose-200 hover:bg-rose-500/22 transition-colors cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </motion.button>
      </div>

      {isProcessing && (
        <div className="absolute inset-x-0 bottom-0 h-[2.5px] dz-progress-track pointer-events-none">
          <div className="dz-progress-bar" />
        </div>
      )}
    </motion.div>
  );
}
