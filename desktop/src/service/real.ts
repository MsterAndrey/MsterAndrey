import { invoke } from '@tauri-apps/api/core';
import type { ActivityEvent, AiStatus, Compartment, DeviceStatus, FileVersion, NexusService, RestorePlan, SentinelStatus } from './types';

/**
 * Servicio REAL: llama a los comandos de Rust de la aplicación (desktop/src-tauri).
 * Cifrado con nexus-vault-local, claves en el TPM 2.0 y confirmaciones con Windows Hello en Rust.
 */

type CompartmentDto = { id: string; tipo: 'cliente' | 'caso'; nombre: string; archivos: number };
type FileDto = { nombre: string; version: number; versiones: number; modificado: number; autor: string; tamano: number };
type EventDto = { id: string; cuando: number; quien: string; que: string; categoria: ActivityEvent['categoria']; recibo: number };

const fecha = (unix: number) =>
  new Date(unix * 1000).toLocaleString('es-CO', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });

const tamano = (b: number) =>
  b < 1024 ? `${b} B` : b < 1024 ** 2 ? `${(b / 1024).toFixed(0)} KB` : `${(b / 1024 ** 2).toFixed(1)} MB`;

const toCompartment = (c: CompartmentDto): Compartment => ({ ...c, estado: 'protegida' });

type PropuestaDto = { carpeta_id: string; carpeta: string; momento: number; momento_texto: string; explicacion: string; resumen: string };

const noAi = () => Promise.reject(new Error('En la versión instalable, la restauración propuesta por CIPHER AI se ejecuta con restoreAt (Windows Hello en el motor).'));

/** CIPHER AI con el modelo local: el motor valida la propuesta y compone el resumen que se confirma. */
async function proposeRestore(peticion: string): Promise<RestorePlan> {
  const p = await invoke<PropuestaDto>('ai_propose', { peticion, offsetMin: -new Date().getTimezoneOffset() });
  return {
    compartmentId: p.carpeta_id,
    compartimento: p.carpeta,
    puntoEnElTiempo: p.momento_texto,
    archivos: [],
    destino: 'Una carpeta nueva con lo recuperado (las versiones actuales no se tocan)',
    resumen: p.resumen,
    at: p.momento,
    explicacion: p.explicacion,
  };
}

export const realService: NexusService = {
  modo: 'real',
  unlockWithWindowsHello: () => invoke('unlock'),
  lock: () => invoke('lock'),
  deviceStatus: () => invoke<DeviceStatus>('device_status'),
  listCompartments: async () => (await invoke<CompartmentDto[]>('list_compartments')).map(toCompartment),
  createCompartment: async (nombre, tipo) => toCompartment(await invoke<CompartmentDto>('create_compartment', { nombre, tipo })),
  addFiles: (id) => invoke<number>('add_files', { id }),
  listFiles: async (id) =>
    (await invoke<FileDto[]>('list_files', { id })).map(
      (f): FileVersion => ({ nombre: f.nombre, version: f.version, versiones: f.versiones, modificado: fecha(f.modificado), autor: f.autor, tamano: tamano(f.tamano) }),
    ),
  recentActivity: async () =>
    (await invoke<EventDto[]>('activity')).map((e): ActivityEvent => ({ ...e, cuando: fecha(e.cuando) })),
  verifyAuditLog: async () => {
    const r = await invoke<{ entradas: number; detalle: string }>('verify_audit');
    return { resumen: `${r.entradas} entradas, ${r.detalle}` };
  },
  restoreAt: async (id, at, etiqueta) => {
    const r = await invoke<{ restaurados: number; no_presentes: number; carpeta: string; ubicacion: string }>('restore_at', {
      id, at: Math.floor(at.getTime() / 1000), etiqueta,
    });
    return { restaurados: r.restaurados, noPresentes: r.no_presentes, carpeta: r.carpeta, ubicacion: r.ubicacion };
  },
  reveal: (ubicacion) => invoke('reveal', { path: ubicacion }),
  sentinelStatus: () => invoke<SentinelStatus>('sentinel_status'),
  sentinelUnfreeze: (id) => invoke<void>('sentinel_unfreeze', { id }),
  sentinelFreeze: (id) => invoke<void>('sentinel_freeze', { id }),
  sentinelSuppress: (id, horas, motivo) => invoke<void>('sentinel_suppress', { id, horas, motivo }),
  sentinelAck: (alerta) => invoke<void>('sentinel_ack', { alerta }),
  aiStatus: () => invoke<AiStatus>('ai_status'),
  configureAi: async (nombre, endpoint, modelo) => (await invoke<{ modelos: string[] }>('ai_configure', { nombre, endpoint, modelo })).modelos,
  proposeRestore,
  prepareRestore: noAi,
  confirmWithWindowsHello: noAi,
};

/** ¿Se ejecuta dentro de la aplicación de escritorio (Tauri)? */
export const isDesktopApp = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
