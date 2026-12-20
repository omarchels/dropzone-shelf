import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import {
  Check,
  Copy,
  Flame,
  Home,
  Loader2,
  Lock,
  Power,
  ShieldCheck,
  Smartphone,
  Wifi,
  X,
} from './Icons';
import { BUTTON_HOVER, BUTTON_TAP, ICON_BUTTON_HOVER, ICON_BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';
import type { LocalDropInfo } from '../types/shelf';

type NetworkMode = 'home' | 'public';

interface LocalDropModalProps {
  open: boolean;
  starting: boolean;
  info: LocalDropInfo;
  onStart: (pin: string | null, burnAfterDownload: boolean, useHttps: boolean) => void;
  onMinimize: () => void;
  onStop: () => void;
}

function formatCountdown(expiresAt: number | null, nowMs: number): string {
  if (!expiresAt) return '05:00';
  const remainingSec = Math.max(0, Math.floor((expiresAt - nowMs) / 1000));
  const min = Math.floor(remainingSec / 60);
  const sec = remainingSec % 60;
  return `${String(min).padStart(2, '0')}:${String(sec).padStart(2, '0')}`;
}

export function LocalDropModal({
  open,
  starting,
  info,
  onStart,
  onMinimize,
  onStop,
}: LocalDropModalProps) {
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [copied, setCopied] = useState(false);
  const [pin, setPin] = useState('');
  const [burnAfterDownload, setBurnAfterDownload] = useState(false);
  const [networkMode, setNetworkMode] = useState<NetworkMode>(() =>
    info.running ? (info.httpsEnabled ? 'public' : 'home') : 'home',
  );

  useEffect(() => {
    if (info.running) {
      setNetworkMode(info.httpsEnabled ? 'public' : 'home');
    }
  }, [info.running, info.httpsEnabled]);

  useEffect(() => {
    if (!open || !info.running) return;
    setNowMs(Date.now());
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [open, info.running]);

  const handleCopyUrl = async () => {
    if (!info.url) return;
    try {
      await navigator.clipboard.writeText(info.url);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard error
    }
  };

  const handleGeneratePin = () => {
    const val = Math.floor(1000 + Math.random() * 9000);
    setPin(String(val));
  };

  const handleSelectMode = (mode: NetworkMode) => {
    if (mode === networkMode) return;
    setNetworkMode(mode);
    if (info.running && !starting) {
      onStart(pin.length === 4 ? pin : null, burnAfterDownload, mode === 'public');
    }
  };

  const pinValid = pin.length === 0 || /^\d{4}$/.test(pin);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.18 }}
          className="absolute inset-0 z-40 bg-[#0d0905]/72 backdrop-blur-lg flex items-center justify-center p-3"
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.93, y: 12, filter: 'blur(8px)' }}
            animate={{ opacity: 1, scale: 1, y: 0, filter: 'blur(0px)' }}
            exit={{
              opacity: 0,
              scale: 0.95,
              y: 8,
              filter: 'blur(6px)',
              transition: { duration: 0.15 },
            }}
            transition={SPRING_PHYSICS}
            className="w-full rounded-2xl bg-[#19120b]/92 border border-amber-300/25 shadow-[inset_0_1px_0_rgba(253,230,138,0.25),0_25px_50px_rgba(0,0,0,0.75)] p-3.5 flex flex-col items-center text-center"
          >
            <div className="w-full flex items-center justify-between mb-2.5">
              <div className="flex items-center gap-2 text-[13px] font-semibold text-white/95">
                <Smartphone className="w-4 h-4 text-amber-300" />
                <span>Local Drop</span>
              </div>
              <motion.button
                type="button"
                whileHover={ICON_BUTTON_HOVER}
                whileTap={ICON_BUTTON_TAP}
                transition={SPRING_PHYSICS}
                onClick={onMinimize}
                title={info.running ? 'Свернуть (сервер продолжит работать)' : 'Закрыть'}
                className="p-1 rounded-lg text-white/55 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
              >
                <X className="w-4 h-4" />
              </motion.button>
            </div>

            {/* Animated segmented network mode switcher with layoutId pill */}
            <div className="relative w-full grid grid-cols-2 p-1 rounded-xl bg-white/[0.05] border border-white/10 mb-3 select-none">
              <button
                type="button"
                onClick={() => handleSelectMode('home')}
                className={`relative z-10 flex flex-col items-center justify-center py-1.5 px-1.5 rounded-lg transition-colors cursor-pointer ${
                  networkMode === 'home' ? 'text-amber-50' : 'text-white/55 hover:text-white/80'
                }`}
              >
                {networkMode === 'home' && (
                  <motion.div
                    layoutId="local-drop-network-pill"
                    transition={SPRING_PHYSICS}
                    className="absolute inset-0 rounded-lg bg-amber-500/22 border border-amber-300/40 shadow-[inset_0_1px_0_rgba(253,230,138,0.24),0_0_16px_rgba(245,158,11,0.16)] -z-10"
                  />
                )}
                <span className="flex items-center gap-1 text-[10.5px] font-semibold leading-tight">
                  <Home className="w-3 h-3 text-amber-300" />
                  <span>Домашний Wi-Fi</span>
                </span>
                <span className="text-[9.5px] text-amber-100/60 mt-0.5">быстро, HTTP</span>
              </button>

              <button
                type="button"
                onClick={() => handleSelectMode('public')}
                className={`relative z-10 flex flex-col items-center justify-center py-1.5 px-1.5 rounded-lg transition-colors cursor-pointer ${
                  networkMode === 'public' ? 'text-amber-50' : 'text-white/55 hover:text-white/80'
                }`}
              >
                {networkMode === 'public' && (
                  <motion.div
                    layoutId="local-drop-network-pill"
                    transition={SPRING_PHYSICS}
                    className="absolute inset-0 rounded-lg bg-amber-500/22 border border-amber-300/40 shadow-[inset_0_1px_0_rgba(253,230,138,0.24),0_0_16px_rgba(245,158,11,0.16)] -z-10"
                  />
                )}
                <span className="flex items-center gap-1 text-[10.5px] font-semibold leading-tight">
                  <Lock className="w-3 h-3 text-amber-300" />
                  <span>Публичный Wi-Fi</span>
                </span>
                <span className="text-[9.5px] text-amber-100/60 mt-0.5">HTTPS + TLS</span>
              </button>
            </div>

            {starting ? (
              <div className="w-full py-10 flex flex-col items-center gap-3">
                <Loader2 className="w-7 h-7 text-amber-300 animate-spin" />
                <span className="text-[12px] text-amber-100/70">
                  {networkMode === 'public'
                    ? 'Генерация TLS-сертификата и запуск…'
                    : 'Запуск быстрого HTTP-сервера…'}
                </span>
                <div className="w-40 h-1 rounded-full dz-progress-track">
                  <div className="dz-progress-bar" />
                </div>
              </div>
            ) : !info.running || !info.qrSvg ? (
              <div className="w-full flex flex-col gap-2.5 text-left">
                <div className="p-2.5 rounded-xl bg-white/[0.06] border border-white/10 text-[11px] text-white/80 leading-relaxed">
                  {networkMode === 'home' ? (
                    <>
                      <div className="flex items-center gap-1.5 text-amber-300 font-semibold mb-0.5">
                        <Wifi className="w-3.5 h-3.5" />
                        <span>Мгновенное открытие без SSL-предупреждений</span>
                      </div>
                      Идеально для своей сети. Привязка к первому устройству и токен-ссылка всё равно
                      активны.
                    </>
                  ) : (
                    <>
                      <div className="flex items-center gap-1.5 text-amber-300 font-semibold mb-0.5">
                        <Lock className="w-3.5 h-3.5" />
                        <span>Шифрование трафика (TLS)</span>
                      </div>
                      Одноразовый сертификат для кафе и общественных сетей. Нажмите в браузере:
                      «Дополнительно → Перейти».
                    </>
                  )}
                </div>

                <div className="flex flex-col gap-1">
                  <div className="flex items-center justify-between text-[11px] text-amber-100/65">
                    <span>PIN-код (4 цифры, опционально)</span>
                    <button
                      type="button"
                      onClick={handleGeneratePin}
                      className="text-[10.5px] font-medium text-amber-300 hover:text-amber-200 transition-colors cursor-pointer"
                    >
                      Сгенерировать
                    </button>
                  </div>
                  <input
                    type="text"
                    inputMode="numeric"
                    maxLength={4}
                    value={pin}
                    onChange={(e) => setPin(e.target.value.replace(/\D/g, '').slice(0, 4))}
                    placeholder="Без PIN"
                    className="w-full px-3 py-1.5 rounded-xl bg-white/[0.06] border border-white/12 focus:border-amber-300/60 outline-none text-[14px] font-mono tracking-[0.28em] text-amber-50 text-center placeholder:tracking-normal placeholder:text-white/35"
                  />
                </div>

                <label className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-white/[0.06] border border-white/10 cursor-pointer select-none">
                  <span className="flex items-center gap-2 text-[11px] text-white/85">
                    <Flame className="w-3.5 h-3.5 text-amber-300 shrink-0" />
                    <span>Удалить с полки после скачивания</span>
                  </span>
                  <input
                    type="checkbox"
                    checked={burnAfterDownload}
                    onChange={(e) => setBurnAfterDownload(e.target.checked)}
                    className="accent-amber-500 w-4 h-4 cursor-pointer"
                  />
                </label>

                <div className="w-full grid grid-cols-2 gap-2 pt-0.5">
                  <motion.button
                    type="button"
                    whileHover={BUTTON_HOVER}
                    whileTap={BUTTON_TAP}
                    transition={SPRING_PHYSICS}
                    onClick={onMinimize}
                    className="py-2 rounded-xl text-[12px] font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-white/10 text-white/88 transition-colors cursor-pointer"
                  >
                    Отмена
                  </motion.button>
                  <motion.button
                    type="button"
                    disabled={!pinValid}
                    whileHover={pinValid ? BUTTON_HOVER : undefined}
                    whileTap={pinValid ? BUTTON_TAP : undefined}
                    transition={SPRING_PHYSICS}
                    onClick={() =>
                      onStart(
                        pin.length === 4 ? pin : null,
                        burnAfterDownload,
                        networkMode === 'public',
                      )
                    }
                    className="py-2 rounded-xl text-[12px] font-semibold bg-amber-500/24 hover:bg-amber-500/34 disabled:opacity-40 border border-amber-300/40 text-amber-50 shadow-[inset_0_1px_0_rgba(253,230,138,0.3),0_0_20px_rgba(245,158,11,0.18)] transition-colors cursor-pointer"
                  >
                    Запустить
                  </motion.button>
                </div>
              </div>
            ) : (
              <>
                <motion.div
                  key={info.url ?? 'qr'}
                  initial={{ opacity: 0, scale: 0.92 }}
                  animate={{ opacity: 1, scale: 1 }}
                  transition={SPRING_PHYSICS}
                  className="w-40 h-40 rounded-2xl bg-white p-2 shadow-[0_12px_28px_-10px_rgba(0,0,0,0.65)] border border-amber-300/35 flex items-center justify-center"
                >
                  <img
                    src={`data:image/svg+xml;utf8,${encodeURIComponent(info.qrSvg)}`}
                    alt="Local Drop QR"
                    className="w-full h-full object-contain pointer-events-none"
                  />
                </motion.div>

                <div className="flex flex-wrap items-center justify-center gap-1.5 mt-2">
                  <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[9.5px] font-semibold bg-amber-500/18 border border-amber-300/30 text-amber-100">
                    {info.httpsEnabled ? (
                      <>
                        <Lock className="w-2.5 h-2.5" />
                        HTTPS
                      </>
                    ) : (
                      <>
                        <Wifi className="w-2.5 h-2.5" />
                        HTTP
                      </>
                    )}
                  </span>
                  <span
                    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[9.5px] font-medium border ${
                      info.deviceLocked
                        ? 'bg-amber-500/24 border-amber-300/45 text-amber-50'
                        : 'bg-white/[0.06] border-white/12 text-white/55'
                    }`}
                  >
                    <ShieldCheck className="w-2.5 h-2.5" />
                    {info.deviceLocked ? 'Привязано' : 'Ожидание'}
                  </span>
                  {info.pinEnabled && (
                    <span className="inline-flex items-center px-2 py-0.5 rounded-full text-[9.5px] font-semibold bg-amber-500/16 border border-amber-300/30 text-amber-100">
                      PIN
                    </span>
                  )}
                  {info.burnAfterDownload && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[9.5px] font-semibold bg-orange-500/18 border border-orange-300/40 text-orange-100">
                      <Flame className="w-2.5 h-2.5" />
                      Сгорание
                    </span>
                  )}
                </div>

                {info.httpsEnabled ? (
                  <p className="w-full text-[10.5px] text-amber-100/82 bg-amber-500/12 border border-amber-300/25 rounded-xl px-2.5 py-1.5 mt-2 leading-snug">
                    Нажмите в браузере: <strong className="text-amber-200">Дополнительно → Перейти</strong>
                  </p>
                ) : (
                  <p className="w-full text-[10.5px] text-white/70 bg-white/[0.06] border border-white/10 rounded-xl px-2.5 py-1.5 mt-2 leading-snug">
                    Домашний HTTP: открывается сразу без предупреждения о сертификате
                  </p>
                )}

                {info.url && (
                  <div className="w-full mt-2 flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-white/[0.06] border border-white/12">
                    <span className="text-[10.5px] font-mono text-amber-100 truncate flex-1 text-left">
                      {info.url}
                    </span>
                    <motion.button
                      type="button"
                      whileHover={ICON_BUTTON_HOVER}
                      whileTap={ICON_BUTTON_TAP}
                      transition={SPRING_PHYSICS}
                      onClick={() => void handleCopyUrl()}
                      title="Копировать ссылку"
                      className="p-1 rounded-md text-white/60 hover:text-amber-100 hover:bg-amber-500/18 shrink-0 transition-colors cursor-pointer"
                    >
                      {copied ? (
                        <Check className="w-3.5 h-3.5 text-amber-300" />
                      ) : (
                        <Copy className="w-3.5 h-3.5" />
                      )}
                    </motion.button>
                  </div>
                )}

                <div className="w-full grid grid-cols-2 gap-2 mt-2 text-[10.5px]">
                  <div className="px-2.5 py-1.5 rounded-lg bg-white/[0.06] border border-white/10">
                    <div className="text-white/48">Автоотключение</div>
                    <div className="text-white/95 font-semibold tabular-nums mt-0.5">
                      {formatCountdown(info.expiresAt, nowMs)}
                    </div>
                  </div>
                  <div className="px-2.5 py-1.5 rounded-lg bg-white/[0.06] border border-white/10">
                    <div className="text-white/48">Получено</div>
                    <div className="text-amber-300 font-semibold tabular-nums mt-0.5">
                      {info.uploadedCount}
                    </div>
                  </div>
                </div>

                <div className="w-full grid grid-cols-2 gap-2 mt-2.5">
                  <motion.button
                    type="button"
                    whileHover={BUTTON_HOVER}
                    whileTap={BUTTON_TAP}
                    transition={SPRING_PHYSICS}
                    onClick={onMinimize}
                    className="py-1.5 rounded-xl text-[12px] font-medium bg-white/[0.07] hover:bg-white/[0.12] border border-white/10 text-white/90 transition-colors cursor-pointer"
                  >
                    Свернуть
                  </motion.button>
                  <motion.button
                    type="button"
                    whileHover={BUTTON_HOVER}
                    whileTap={BUTTON_TAP}
                    transition={SPRING_PHYSICS}
                    onClick={onStop}
                    className="flex items-center justify-center gap-1.5 py-1.5 rounded-xl text-[12px] font-medium bg-rose-500/20 hover:bg-rose-500/30 border border-rose-400/42 text-rose-100 transition-colors cursor-pointer"
                  >
                    <Power className="w-3.5 h-3.5" />
                    <span>Стоп</span>
                  </motion.button>
                </div>
              </>
            )}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
