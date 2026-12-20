import { type MouseEvent } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Plus } from './Icons';
import { EmptyDropZone } from './EmptyDropZone';
import { ShelfItemCard } from './ShelfItemCard';
import { BUTTON_HOVER, BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';
import type { ShelfItem } from '../types/shelf';

interface ShelfListProps {
  items: ShelfItem[];
  selectedIds: Set<string>;
  draggingIds: Set<string>;
  processingIds: Set<string>;
  onSelectItem: (id: string, e: MouseEvent) => void;
  onStartDrag: (id: string) => void;
  onClearSelection: () => void;
  onRemoveItem: (id: string) => void;
  onOpenLocation: (path: string) => void;
  onCopySnippet: (text: string) => void;
  onPickFiles: () => void;
}

export function ShelfList({
  items,
  selectedIds,
  draggingIds,
  processingIds,
  onSelectItem,
  onStartDrag,
  onClearSelection,
  onRemoveItem,
  onOpenLocation,
  onCopySnippet,
  onPickFiles,
}: ShelfListProps) {
  if (items.length === 0) {
    return <EmptyDropZone onPickFiles={onPickFiles} />;
  }

  return (
    <div
      onClick={onClearSelection}
      className="flex-1 overflow-y-auto acrylic-scroll px-3 py-2.5 flex flex-col gap-2 min-h-0"
    >
      <AnimatePresence initial={false} mode="popLayout">
        {items.map((item) => (
          <ShelfItemCard
            key={item.id}
            item={item}
            selected={selectedIds.has(item.id)}
            isDragging={draggingIds.has(item.id)}
            isProcessing={processingIds.has(item.id)}
            onSelect={onSelectItem}
            onStartDrag={onStartDrag}
            onRemove={onRemoveItem}
            onOpenLocation={onOpenLocation}
            onCopySnippet={onCopySnippet}
          />
        ))}
      </AnimatePresence>

      <motion.button
        type="button"
        layout
        whileHover={BUTTON_HOVER}
        whileTap={BUTTON_TAP}
        transition={SPRING_PHYSICS}
        onClick={(e) => {
          e.stopPropagation();
          onPickFiles();
        }}
        className="group mx-auto mt-1 rounded-full px-5 py-2 bg-white/[0.08] hover:bg-amber-500/22 border border-white/15 hover:border-amber-300/40 text-white/90 hover:text-amber-50 text-[12px] font-medium shadow-[inset_0_1px_0_rgba(255,255,255,0.22)] hover:shadow-[inset_0_1px_0_rgba(253,230,138,0.38),0_0_18px_rgba(245,158,11,0.18)] inline-flex items-center justify-center gap-1.5 cursor-pointer transition-colors shrink-0"
      >
        <Plus className="w-3.5 h-3.5 text-white/80 group-hover:text-amber-200 shrink-0 transition-colors" />
        <span>Файлы</span>
      </motion.button>
    </div>
  );
}
