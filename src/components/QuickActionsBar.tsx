import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import {
  Archive,
  ArrowLeftRight,
  FilePlus2,
  ImageDown,
  Loader2,
  ScanText,
  ShieldCheck,
  SlidersHorizontal,
  X,
} from './Icons';
import { BUTTON_HOVER, BUTTON_TAP, ICON_BUTTON_HOVER, ICON_BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';
import type {
  ImageOutputFormat,
  OfficeTargetFormat,
  QuickActionBusy,
  ShelfItem,
} from '../types/shelf';

interface QuickActionsBarProps {
  items: ShelfItem[];
  selectedIds: Set<string>;
  busyAction: QuickActionBusy;
  onSetAutoHidePaused: (paused: boolean) => void;
  onZip: (itemIds: string[]) => void;
  onCompressImages: (itemIds: string[], format: ImageOutputFormat, quality: number) => void;
  onMergePdfs: (itemIds: string[]) => void;
  onStripMetadata: (itemIds: string[]) => void;
  onOcrImage: (itemId: string) => void;
  onImagesToPdf: (itemIds: string[]) => void;
  onPdfToImages: (itemIds: string[]) => void;
  onConvertOffice: (itemIds: string[], targetFormat: OfficeTargetFormat) => void;
}

const QUALITY_PRESETS = [60, 80, 90] as const;

const BUSY_LABELS: Record<Exclude<QuickActionBusy, null>, string> = {
  zip: 'Упаковка в ZIP…',
  compress: 'Сжатие изображений…',
  pdf: 'Объединение PDF…',
  convert: 'Конвертация…',
  ocr: 'Распознавание текста (OCR)…',
  strip: 'Очистка метаданных…',
};

export function QuickActionsBar({
  items,
  selectedIds,
  busyAction,
  onSetAutoHidePaused,
  onZip,
  onCompressImages,
  onMergePdfs,
  onStripMetadata,
  onOcrImage,
  onImagesToPdf,
  onPdfToImages,
  onConvertOffice,
}: QuickActionsBarProps) {
  const [compressOpen, setCompressOpen] = useState(false);
  const [convertOpen, setConvertOpen] = useState(false);
  const [format, setFormat] = useState<ImageOutputFormat>('webp');
  const [quality, setQuality] = useState<number>(80);

  const targets =
    selectedIds.size > 0 ? items.filter((item) => selectedIds.has(item.id)) : items;
  const targetIds = targets.map((item) => item.id);
  const imageIds = targets.filter((item) => item.kind === 'image').map((item) => item.id);
  const pdfIds = targets.filter((item) => item.kind === 'pdf').map((item) => item.id);
  const metaIds = targets
    .filter((item) => item.kind === 'image' || item.kind === 'pdf')
    .map((item) => item.id);
  const docxIds = targets
    .filter((item) => item.extension === 'docx' || item.extension === 'doc')
    .map((item) => item.id);
  const pptxIds = targets
    .filter((item) => item.extension === 'pptx' || item.extension === 'ppt')
    .map((item) => item.id);

  const canZip = targetIds.length >= 1 && busyAction === null;
  const canCompress = imageIds.length >= 1 && busyAction === null;
  const canMergePdf = pdfIds.length >= 2 && busyAction === null;
  const canConvert =
    (imageIds.length >= 1 || pdfIds.length >= 1 || docxIds.length >= 1 || pptxIds.length >= 1) &&
    busyAction === null;
  const canOcr = imageIds.length >= 1 && busyAction === null;
  const canStrip = metaIds.length >= 1 && busyAction === null;

  useEffect(() => {
    const paused = compressOpen || convertOpen;
    onSetAutoHidePaused(paused);
    return () => {
      if (paused) onSetAutoHidePaused(false);
    };
  }, [compressOpen, convertOpen, onSetAutoHidePaused]);

  useEffect(() => {
    if (imageIds.length === 0 && compressOpen) {
      setCompressOpen(false);
    }
  }, [imageIds.length, compressOpen]);

  useEffect(() => {
    if (
      convertOpen &&
      imageIds.length === 0 &&
      pdfIds.length === 0 &&
      docxIds.length === 0 &&
      pptxIds.length === 0
    ) {
      setConvertOpen(false);
    }
  }, [convertOpen, imageIds.length, pdfIds.length, docxIds.length, pptxIds.length]);

  const scopeLabel =
    selectedIds.size > 0 ? `Выбрано: ${selectedIds.size}` : `На полке: ${items.length}`;

  const handleRunCompress = () => {
    setCompressOpen(false);
    onCompressImages(imageIds, format, quality);
  };

  const toggleCompress = () => {
    setConvertOpen(false);
    setCompressOpen((prev) => !prev);
  };

  const toggleConvert = () => {
    setCompressOpen(false);
    setConvertOpen((prev) => !prev);
  };

  const btnBase =
    'group flex items-center justify-center gap-1.5 h-8.5 px-2 rounded-xl text-[11px] font-medium border transition-colors whitespace-nowrap';
  const btnEnabled =
    'bg-white/[0.07] hover:bg-amber-500/20 border-white/[0.14] hover:border-amber-300/40 text-white/90 hover:text-amber-50 shadow-[inset_0_1px_0_rgba(255,255,255,0.16)] cursor-pointer';
  const btnActive =
    'bg-amber-500/24 border-amber-300/45 text-amber-50 shadow-[inset_0_1px_0_rgba(253,230,138,0.32)] cursor-pointer';
  const btnDisabled =
    'bg-white/[0.03] border-white/[0.07] text-white/30 cursor-not-allowed';

  return (
    <footer className="relative px-3.5 py-2.5 border-t border-white/10 bg-transparent shrink-0">
      <AnimatePresence>
        {compressOpen && (
          <motion.div
            initial={{ opacity: 0, y: 10, scale: 0.96, filter: 'blur(6px)' }}
            animate={{ opacity: 1, y: 0, scale: 1, filter: 'blur(0px)' }}
            exit={{ opacity: 0, y: 8, scale: 0.96, filter: 'blur(4px)', transition: { duration: 0.14 } }}
            transition={SPRING_PHYSICS}
            className="absolute bottom-[calc(100%+8px)] inset-x-3 z-30 p-3 rounded-2xl bg-[#1a130c]/92 border border-amber-300/22 shadow-[inset_0_1px_0_rgba(253,230,138,0.22),0_20px_45px_rgba(0,0,0,0.65)] backdrop-blur-2xl"
          >
            <div className="flex items-center justify-between mb-2.5">
              <div className="flex items-center gap-1.5 text-[12px] font-medium text-white/95">
                <SlidersHorizontal className="w-3.5 h-3.5 text-amber-300" />
                <span>Сжатие изображений ({imageIds.length})</span>
              </div>
              <motion.button
                type="button"
                whileHover={ICON_BUTTON_HOVER}
                whileTap={ICON_BUTTON_TAP}
                transition={SPRING_PHYSICS}
                onClick={() => setCompressOpen(false)}
                className="p-1 rounded-md text-white/55 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </motion.button>
            </div>

            <div className="grid grid-cols-2 gap-1.5 mb-2.5">
              {(['webp', 'jpeg'] as const).map((fmt) => (
                <motion.button
                  key={fmt}
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => setFormat(fmt)}
                  className={`py-1 rounded-lg text-[11.5px] font-medium border transition-colors cursor-pointer ${
                    format === fmt
                      ? 'bg-amber-500/24 border-amber-300/45 text-amber-50'
                      : 'bg-white/[0.06] border-white/10 text-white/65 hover:text-white hover:bg-white/[0.10]'
                  }`}
                >
                  {fmt.toUpperCase()}
                </motion.button>
              ))}
            </div>

            <div className="mb-3">
              <div className="flex items-center justify-between text-[11px] text-amber-100/60 mb-1.5">
                <span>Качество</span>
                <span className="font-semibold text-amber-50 tabular-nums">{quality}%</span>
              </div>
              <input
                type="range"
                min={10}
                max={100}
                step={5}
                value={quality}
                onChange={(e) => setQuality(Number(e.target.value))}
                className="w-full accent-amber-400 cursor-pointer"
              />
              <div className="grid grid-cols-3 gap-1.5 mt-1.5">
                {QUALITY_PRESETS.map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    onClick={() => setQuality(preset)}
                    className={`py-0.5 rounded-md text-[10.5px] font-medium border transition-colors cursor-pointer ${
                      quality === preset
                        ? 'bg-amber-500/22 border-amber-300/40 text-amber-50'
                        : 'bg-white/[0.06] border-white/10 text-white/55 hover:text-white hover:bg-white/[0.10]'
                    }`}
                  >
                    {preset}%
                  </button>
                ))}
              </div>
            </div>

            <motion.button
              type="button"
              whileHover={BUTTON_HOVER}
              whileTap={BUTTON_TAP}
              transition={SPRING_PHYSICS}
              onClick={handleRunCompress}
              className="w-full py-1.5 rounded-xl text-[12px] font-medium bg-amber-500/25 hover:bg-amber-500/35 border border-amber-300/40 text-amber-50 shadow-[inset_0_1px_0_rgba(253,230,138,0.28)] transition-colors cursor-pointer"
            >
              Сжать ({imageIds.length})
            </motion.button>
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {convertOpen && (
          <motion.div
            initial={{ opacity: 0, y: 10, scale: 0.96, filter: 'blur(6px)' }}
            animate={{ opacity: 1, y: 0, scale: 1, filter: 'blur(0px)' }}
            exit={{ opacity: 0, y: 8, scale: 0.96, filter: 'blur(4px)', transition: { duration: 0.14 } }}
            transition={SPRING_PHYSICS}
            className="absolute bottom-[calc(100%+8px)] inset-x-3 z-30 p-3 rounded-2xl bg-[#1a130c]/92 border border-amber-300/22 shadow-[inset_0_1px_0_rgba(253,230,138,0.22),0_20px_45px_rgba(0,0,0,0.65)] backdrop-blur-2xl"
          >
            <div className="flex items-center justify-between mb-2">
              <div className="flex items-center gap-1.5 text-[12px] font-medium text-white/95">
                <ArrowLeftRight className="w-3.5 h-3.5 text-amber-300" />
                <span>Умная конвертация</span>
              </div>
              <motion.button
                type="button"
                whileHover={ICON_BUTTON_HOVER}
                whileTap={ICON_BUTTON_TAP}
                transition={SPRING_PHYSICS}
                onClick={() => setConvertOpen(false)}
                className="p-1 rounded-md text-white/55 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </motion.button>
            </div>

            <div className="flex flex-col gap-1.5">
              {imageIds.length > 0 && (
                <motion.button
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => {
                    setConvertOpen(false);
                    onImagesToPdf(imageIds);
                  }}
                  className="w-full flex items-center justify-between px-3 py-1.5 rounded-xl text-[11.5px] font-medium bg-white/[0.07] hover:bg-amber-500/18 border border-white/10 hover:border-amber-300/30 text-white/90 transition-colors cursor-pointer"
                >
                  <span>Картинки → PDF</span>
                  <span className="text-[10.5px] font-semibold text-amber-300 tabular-nums">
                    {imageIds.length}
                  </span>
                </motion.button>
              )}
              {pdfIds.length > 0 && (
                <motion.button
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => {
                    setConvertOpen(false);
                    onPdfToImages(pdfIds);
                  }}
                  className="w-full flex items-center justify-between px-3 py-1.5 rounded-xl text-[11.5px] font-medium bg-white/[0.07] hover:bg-amber-500/18 border border-white/10 hover:border-amber-300/30 text-white/90 transition-colors cursor-pointer"
                >
                  <span>PDF → PNG</span>
                  <span className="text-[10.5px] font-semibold text-amber-300 tabular-nums">
                    {pdfIds.length}
                  </span>
                </motion.button>
              )}
              {docxIds.length > 0 && (
                <motion.button
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => {
                    setConvertOpen(false);
                    onConvertOffice(docxIds, 'pdf');
                  }}
                  className="w-full flex items-center justify-between px-3 py-1.5 rounded-xl text-[11.5px] font-medium bg-white/[0.07] hover:bg-amber-500/18 border border-white/10 hover:border-amber-300/30 text-white/90 transition-colors cursor-pointer"
                >
                  <span>DOCX → PDF</span>
                  <span className="text-[10.5px] font-semibold text-amber-300 tabular-nums">
                    {docxIds.length}
                  </span>
                </motion.button>
              )}
              {pptxIds.length > 0 && (
                <motion.button
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => {
                    setConvertOpen(false);
                    onConvertOffice(pptxIds, 'pdf');
                  }}
                  className="w-full flex items-center justify-between px-3 py-1.5 rounded-xl text-[11.5px] font-medium bg-white/[0.07] hover:bg-amber-500/18 border border-white/10 hover:border-amber-300/30 text-white/90 transition-colors cursor-pointer"
                >
                  <span>PPTX → PDF</span>
                  <span className="text-[10.5px] font-semibold text-amber-300 tabular-nums">
                    {pptxIds.length}
                  </span>
                </motion.button>
              )}
              {pdfIds.length > 0 && (
                <motion.button
                  type="button"
                  whileHover={BUTTON_HOVER}
                  whileTap={BUTTON_TAP}
                  transition={SPRING_PHYSICS}
                  onClick={() => {
                    setConvertOpen(false);
                    onConvertOffice(pdfIds, 'docx');
                  }}
                  className="w-full flex items-center justify-between px-3 py-1.5 rounded-xl text-[11.5px] font-medium bg-white/[0.07] hover:bg-amber-500/18 border border-white/10 hover:border-amber-300/30 text-white/90 transition-colors cursor-pointer"
                >
                  <span>PDF → DOCX</span>
                  <span className="text-[10.5px] font-semibold text-amber-300 tabular-nums">
                    {pdfIds.length}
                  </span>
                </motion.button>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {busyAction && (
          <motion.div
            initial={{ opacity: 0, height: 0, marginBottom: 0 }}
            animate={{ opacity: 1, height: 'auto', marginBottom: 8 }}
            exit={{ opacity: 0, height: 0, marginBottom: 0 }}
            transition={{ duration: 0.18 }}
            className="overflow-hidden"
          >
            <div className="flex items-center justify-between text-[10.5px] font-medium text-amber-200 mb-1">
              <span>{BUSY_LABELS[busyAction]}</span>
              <Loader2 className="w-3 h-3 text-amber-300 animate-spin" />
            </div>
            <div className="w-full h-1 rounded-full dz-progress-track">
              <div className="dz-progress-bar" />
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <div className="flex items-center justify-between mb-2">
        <span className="text-[11px] font-medium text-amber-100/55 tabular-nums">{scopeLabel}</span>
        <span className="text-[10px] text-amber-100/38">
          {selectedIds.size > 0 ? 'Для выбранных' : 'Для всей полки'}
        </span>
      </div>

      <div className="grid grid-cols-3 gap-1.5">
        <motion.button
          type="button"
          disabled={!canZip}
          whileHover={canZip ? BUTTON_HOVER : undefined}
          whileTap={canZip ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={() => onZip(targetIds)}
          title="Собрать в ZIP-архив"
          className={`${btnBase} ${canZip ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'zip' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <Archive className={`w-3.5 h-3.5 shrink-0 transition-colors ${canZip ? 'text-white/75 group-hover:text-amber-300' : 'text-white/25'}`} />
          )}
          <span>В ZIP</span>
        </motion.button>

        <motion.button
          type="button"
          disabled={!canCompress}
          whileHover={canCompress ? BUTTON_HOVER : undefined}
          whileTap={canCompress ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={toggleCompress}
          title={
            imageIds.length > 0
              ? 'Сжать изображения в WebP/JPEG'
              : 'Добавьте или выберите изображения'
          }
          className={`${btnBase} ${compressOpen ? btnActive : canCompress ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'compress' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <ImageDown className={`w-3.5 h-3.5 shrink-0 transition-colors ${canCompress ? (compressOpen ? 'text-amber-300' : 'text-white/75 group-hover:text-amber-300') : 'text-white/25'}`} />
          )}
          <span>Сжать</span>
        </motion.button>

        <motion.button
          type="button"
          disabled={!canMergePdf}
          whileHover={canMergePdf ? BUTTON_HOVER : undefined}
          whileTap={canMergePdf ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={() => onMergePdfs(pdfIds)}
          title={
            pdfIds.length >= 2
              ? 'Объединить выбранные PDF в один документ'
              : 'Нужно минимум 2 PDF-файла'
          }
          className={`${btnBase} ${canMergePdf ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'pdf' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <FilePlus2 className={`w-3.5 h-3.5 shrink-0 transition-colors ${canMergePdf ? 'text-white/75 group-hover:text-amber-300' : 'text-white/25'}`} />
          )}
          <span>Склеить</span>
        </motion.button>

        <motion.button
          type="button"
          disabled={!canConvert}
          whileHover={canConvert ? BUTTON_HOVER : undefined}
          whileTap={canConvert ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={toggleConvert}
          title="Конвертация: Картинки↔PDF, PDF→PNG, DOCX↔PDF, PPTX→PDF"
          className={`${btnBase} ${convertOpen ? btnActive : canConvert ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'convert' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <ArrowLeftRight className={`w-3.5 h-3.5 shrink-0 transition-colors ${canConvert ? (convertOpen ? 'text-amber-300' : 'text-white/75 group-hover:text-amber-300') : 'text-white/25'}`} />
          )}
          <span>Конверт.</span>
        </motion.button>

        <motion.button
          type="button"
          disabled={!canOcr}
          whileHover={canOcr ? BUTTON_HOVER : undefined}
          whileTap={canOcr ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={() => {
            if (imageIds[0]) onOcrImage(imageIds[0]);
          }}
          title={
            imageIds.length > 0
              ? 'Распознать текст с изображения (офлайн Windows OCR)'
              : 'Выберите изображение или скриншот'
          }
          className={`${btnBase} ${canOcr ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'ocr' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <ScanText className={`w-3.5 h-3.5 shrink-0 transition-colors ${canOcr ? 'text-white/75 group-hover:text-amber-300' : 'text-white/25'}`} />
          )}
          <span>OCR</span>
        </motion.button>

        <motion.button
          type="button"
          disabled={!canStrip}
          whileHover={canStrip ? BUTTON_HOVER : undefined}
          whileTap={canStrip ? BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={() => onStripMetadata(metaIds)}
          title={
            metaIds.length > 0
              ? 'Очистить EXIF/GPS (изображения) и метаданные PDF'
              : 'Выберите изображения или PDF'
          }
          className={`${btnBase} ${canStrip ? btnEnabled : btnDisabled}`}
        >
          {busyAction === 'strip' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300 shrink-0" />
          ) : (
            <ShieldCheck className={`w-3.5 h-3.5 shrink-0 transition-colors ${canStrip ? 'text-white/75 group-hover:text-amber-300' : 'text-white/25'}`} />
          )}
          <span>Без EXIF</span>
        </motion.button>
      </div>
    </footer>
  );
}
