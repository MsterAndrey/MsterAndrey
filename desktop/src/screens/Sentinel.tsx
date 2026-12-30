import { useState } from 'react';
import type { Compartment, NexusService, SentinelAlert, SentinelStatus } from '../service/types';
import { Icon } from '../components/Icon';
import s from './screens.module.css';

type Props = {
  service: NexusService;
  status: SentinelStatus;
  compartments: Compartment[];
  onChanged: () => void;
  /** Abre la recuperación de la carpeta en el instante indicado (unix). */
  onRestore: (c: Compartment, antesDe: number) => void;
};

const fecha = (ts: number) =>
  new Date(ts * 1000).toLocaleString('es-CO', { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' });

function evidencia(a: SentinelAlert) {
  const ext = Object.entries(a.evidencia.extensiones).map(([e, n]) => `.${e} ×${n}`.replace('.(sin extensión)', 'sin extensión')).join(' · ');
  return `${a.evidencia.parecen_cifradas} de ${a.evidencia.versiones} versiones parecen cifradas${a.evidencia.cambios_de_formato ? ` · ${a.evidencia.cambios_de_formato} cambiaron de formato` : ''}${ext ? ` · ${ext}` : ''}`;
}

const ACCION: Record<SentinelAlert['accion'], string> = {
  congelada: 'Carpeta congelada automáticamente',
  simulada: 'Modo simulación: se habría congelado la carpeta',
  propuesta: 'Se propone congelar la carpeta (el límite de acciones automáticas está activo)',
  solo_aviso: 'Sólo aviso',
  suprimida: 'No se congeló: hay una excepción temporal vigente para esta carpeta',
};

/** Avisos de NEXUS SENTINEL. Sólo se muestran si hay algo que atender. */
export function SentinelPanel({ service, status, compartments, onChanged, onRestore }: Props) {
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [excepcion, setExcepcion] = useState<string | null>(null);
  const run = async (k: string, f: () => Promise<void>) => {
    setBusy(k);
    setErr(null);
    try {
      await f();
      onChanged();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  };
  const congeladas = new Set(status.congeladas.map(([id]) => id));
  const pendientes = status.alertas.filter((a) => !a.atendida && !congeladas.has(a.carpeta));
  if (status.congeladas.length === 0 && pendientes.length === 0) return null;
  const nombre = (id: string, n?: string | null) => n ?? compartments.find((c) => c.id === id)?.nombre ?? 'carpeta eliminada';

  return (
    <section className={s.sentinel} aria-label="Alertas de NEXUS SENTINEL">
      {err && <p className={s.error} role="alert">{err}</p>}
      {status.congeladas.map(([id, n, desde]) => {
        const a = status.alertas.find((x) => x.carpeta === id && x.accion === 'congelada');
        const c = compartments.find((x) => x.id === id);
        const antes = a ? a.ts - a.evidencia.ventana_s : desde;
        return (
          <div key={id} className={`panel ${s.sentinelCard} ${s.sentinelAlta}`} role="alert">
            <div className={s.sentinelHead}>
              <Icon name="shield" size={18} />
              <strong>SENTINEL congeló «{nombre(id, n)}» (sólo lectura)</strong>
              <small>desde el {fecha(desde)}</small>
            </div>
            <p>{a ? a.explicacion : 'Se congeló a mano.'} No se aceptarán versiones nuevas hasta que lo revises. Tus versiones anteriores están intactas.</p>
            {a && <p className={s.note}>{evidencia(a)}</p>}
            <p className={s.note}>
              Qué hacer: desconecta el equipo de la red si sospechas un ataque, avisa a quien te da soporte y recupera la carpeta
              al {fecha(antes)}, antes de la alerta.
            </p>
            <div className={s.detailActions}>
              {c && <button type="button" className="btn btn-primary" onClick={() => onRestore(c, antes)}>Recuperar como estaba antes</button>}
              <button type="button" className="btn btn-secondary" disabled={busy !== null} onClick={() => void run(`u${id}`, () => service.sentinelUnfreeze!(id))}>
                {busy === `u${id}` ? 'Esperando Windows Hello…' : 'Descongelar (el equipo está limpio)'}
              </button>
              <button type="button" className="btn btn-secondary" onClick={() => setExcepcion(excepcion === id ? null : id)}>Es un falso positivo…</button>
            </div>
            {excepcion === id && (
              <form
                className={s.form}
                onSubmit={(e) => {
                  e.preventDefault();
                  const d = new FormData(e.currentTarget);
                  void run(`s${id}`, async () => {
                    await service.sentinelSuppress!(id, Number(d.get('horas')), String(d.get('motivo')));
                    await service.sentinelUnfreeze!(id);
                    setExcepcion(null);
                  });
                }}
              >
                <p className={s.note}>
                  Úsalo sólo si tú guardaste a propósito archivos cifrados o comprimidos de un formato raro (por ejemplo, copias cifradas que te
                  envió un cliente). SENTINEL seguirá registrando alertas, pero no congelará esta carpeta durante el tiempo elegido.
                </p>
                <label htmlFor={`ex-motivo-${id}`}>Motivo<input id={`ex-motivo-${id}`} name="motivo" required minLength={5} maxLength={200} /></label>
                <label htmlFor={`ex-horas-${id}`}>Durante
                  <select id={`ex-horas-${id}`} name="horas" defaultValue="24">
                    <option value="4">4 horas</option><option value="24">24 horas</option><option value="72">72 horas</option>
                  </select>
                </label>
                <div className={s.detailActions}>
                  <button type="submit" className="btn btn-secondary" disabled={busy !== null}>{busy === `s${id}` ? 'Esperando Windows Hello…' : 'Crear excepción y descongelar'}</button>
                </div>
              </form>
            )}
          </div>
        );
      })}
      {pendientes.map((a) => (
        <div key={a.id} className={`panel ${s.sentinelCard} ${a.severidad === 'alta' ? s.sentinelAlta : s.sentinelMedia}`}>
          <div className={s.sentinelHead}>
            <Icon name="shield" size={18} />
            <strong>SENTINEL · «{nombre(a.carpeta, a.nombre_carpeta)}»</strong>
            <small>{fecha(a.ts)}</small>
          </div>
          <p>{a.explicacion}</p>
          <p className={s.note}>{evidencia(a)} · {ACCION[a.accion]}</p>
          <div className={s.detailActions}>
            {(a.accion === 'propuesta' || a.accion === 'simulada' || a.severidad === 'media') && (
              <button type="button" className="btn btn-secondary" disabled={busy !== null} onClick={() => void run(`f${a.id}`, () => service.sentinelFreeze!(a.carpeta))}>Congelar la carpeta</button>
            )}
            <button type="button" className="btn btn-secondary" disabled={busy !== null} onClick={() => void run(`a${a.id}`, () => service.sentinelAck!(a.id))}>Revisado</button>
          </div>
        </div>
      ))}
    </section>
  );
}
