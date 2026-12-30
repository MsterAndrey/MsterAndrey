import { invoke } from '@tauri-apps/api/core';
import type { AdminEvent, AdminService, ApprovalRequest, Cargo, Device, FolderAccess, Funcion, Me, Person } from './admin';

/**
 * Consola de administración REAL: llama a los comandos de Rust (desktop/src-tauri/src/server.rs), que firman cada
 * petición a NEXUS Server con la llave del equipo guardada en el TPM. La interfaz no puede firmar nada por su cuenta:
 * sólo dispone de comandos concretos, y las aprobaciones las confirma Windows Hello con un texto que compone el motor.
 */

type PersonDto = { id: string; nombre: string; correo: string; cargo: Cargo; funciones: Funcion[]; estado: Person['estado']; equipos: number };
type FolderDto = { id: string; nombre: string; responsable: string; conflicto_con: string | null; miembros: string[] };
type Accion = { tipo: ApprovalRequest['tipo']; folder?: string; person?: string };
type ApprovalDto = {
  id: string; accion: Accion; solicitante: string; aprobadores: string[]; requeridas: number;
  aprobaciones: Array<[string, number]>; estado: ApprovalRequest['estado']; creada: number; expira: number;
  /** Nombres de lo que involucra la solicitud (los adjunta el servidor a quien puede verla). */
  nombres?: Record<string, string>;
};
type DeviceDto = { id: string; person_id: string; nombre: string; activo: boolean };
type EntriesDto = { tamano: number; entradas: Array<{ indice: number; evento: { ts: number; actor: string; que: string } | null }> };

const fecha = (unix: number) =>
  new Date(unix * 1000).toLocaleString('es-CO', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });

const get = <T>(path: string) => invoke<T>('admin_get', { path });
const action = (accion: string, id: string, otro?: string) =>
  invoke<{ approval_id?: string }>('admin_action', { accion, id, otro: otro ?? null });

async function created(r: { approval_id?: string }): Promise<ApprovalRequest> {
  const a = (await approvalsWithNames()).find((x) => x.id === r.approval_id);
  if (!a) throw new Error('El servidor no devolvió la solicitud creada.');
  return a;
}

const nombres = (people: PersonDto[]) => new Map(people.map((p) => [p.id, p.nombre]));

function describe(a: Accion, n: Map<string, string>, f: Map<string, string>): string {
  const p = n.get(a.person ?? '') ?? a.person ?? '';
  const c = f.get(a.folder ?? '') ?? a.folder ?? '';
  switch (a.tipo) {
    case 'acceso': return `Dar acceso a ${p} a «${c}»`;
    case 'exportacion': return `Exportar la carpeta «${c}»`;
    case 'baja': return `Dar de baja a ${p}`;
    case 'reactivar': return `Reactivar a ${p}`;
    case 'funciones': return `Cambiar las funciones de ${p}`;
    default: return 'Solicitud';
  }
}

async function approvalsWithNames(): Promise<ApprovalRequest[]> {
  const [list, people, folders] = await Promise.all([get<ApprovalDto[]>('/v1/approvals'), get<PersonDto[]>('/v1/people'), get<FolderDto[]>('/v1/folders')]);
  const personas = nombres(people);
  const carpetas = new Map(folders.map((x) => [x.id, x.nombre]));
  const num = (id: string) => Number(id.replace(/\D/g, '')) || 0;
  return list
    .map((a) => {
      // Quien aprueba puede no ver la carpeta: el servidor adjunta los nombres de lo que involucra la solicitud.
      const extra = Object.entries(a.nombres ?? {});
      const n = new Map([...personas, ...extra]);
      const f = new Map([...carpetas, ...extra]);
      return {
        item: {
          id: a.id,
          tipo: a.accion.tipo,
          descripcion: describe(a.accion, n, f),
          solicitanteId: a.solicitante,
          solicitante: n.get(a.solicitante) ?? a.solicitante,
          creada: fecha(a.creada),
          expira: fecha(a.expira),
          requeridas: a.requeridas,
          aprobaciones: a.aprobaciones.map(([id, ts]) => ({ nombre: n.get(id) ?? id, cuando: fecha(ts) })),
          aprobadores: a.aprobadores.map((id) => n.get(id) ?? id).join(', '),
          aprobadoresIds: a.aprobadores,
          estado: a.estado,
        } satisfies ApprovalRequest,
        orden: [a.estado === 'pendiente' ? 1 : 0, a.creada, num(a.id)] as [number, number, number],
      };
    })
    // Pendientes primero; después, las más recientes.
    .sort((x, y) => y.orden[0] - x.orden[0] || y.orden[1] - x.orden[1] || y.orden[2] - x.orden[2])
    .map((x) => x.item);
}

export const adminReal: AdminService = {
  disponible: true,
  helloNativo: true,
  async me() {
    const m = await get<Me>('/v1/me');
    return { id: m.id, nombre: m.nombre, funciones: m.funciones, organizacion: m.organizacion };
  },
  async people() {
    return (await get<PersonDto[]>('/v1/people')).map((p) => ({
      ...p,
      // El servidor aún no registra la hora del último acceso: no se inventa.
      ultimoAcceso: '—',
      credencial: p.equipos > 0 ? 'Windows Hello' : 'Pendiente',
    }));
  },
  async invite(nombre, correo, cargo) {
    const r = await invoke<{ person_id: string; codigo: string }>('admin_invite', { nombre, correo, cargo });
    return {
      person: { id: r.person_id, nombre, correo, cargo, funciones: [], estado: 'invitado', equipos: 0, ultimoAcceso: '—', credencial: 'Pendiente' },
      codigo: r.codigo,
    };
  },
  async suspend(id) { await action('suspender', id); },
  async reactivate(id) { return created(await action('reactivar', id)); },
  async requestOffboarding(id) { return created(await action('baja', id)); },
  async folders(): Promise<FolderAccess[]> {
    const [folders, people] = await Promise.all([get<FolderDto[]>('/v1/folders'), get<PersonDto[]>('/v1/people')]);
    const n = nombres(people);
    const f = new Map(folders.map((x) => [x.id, x.nombre]));
    return folders.map((x) => ({
      compartmentId: x.id,
      carpeta: x.nombre,
      responsable: n.get(x.responsable) ?? x.responsable,
      conflictoCon: x.conflicto_con ? f.get(x.conflicto_con) ?? x.conflicto_con : undefined,
      personas: x.miembros.map((id) => ({ personId: id, nombre: n.get(id) ?? id })),
    }));
  },
  async requestAccess(personId, folderId) { return created(await action('solicitar_acceso', folderId, personId)); },
  async revokeAccess(personId, folderId) { await action('retirar_acceso', folderId, personId); },
  approvals: approvalsWithNames,
  async approve(id) {
    // Windows Hello aparece aquí, mostrado por Windows con el texto que compone el motor.
    await invoke('admin_approve', { id });
    const a = (await approvalsWithNames()).find((x) => x.id === id);
    if (!a) throw new Error('La solicitud ya no existe.');
    return a;
  },
  async reject(id) {
    await action('rechazar', id);
    const a = (await approvalsWithNames()).find((x) => x.id === id);
    if (!a) throw new Error('La solicitud ya no existe.');
    return a;
  },
  async devices(): Promise<Device[]> {
    const [list, people] = await Promise.all([get<DeviceDto[]>('/v1/devices'), get<PersonDto[]>('/v1/people')]);
    const n = nombres(people);
    return list.map((d) => ({
      id: d.id,
      personId: d.person_id,
      persona: n.get(d.person_id) ?? d.person_id,
      nombre: d.nombre,
      sistema: 'Windows',
      // La atestación del TPM al registrar el equipo todavía no se verifica en el servidor: se dice tal cual.
      tpm: 'sin verificar',
      ultimoContacto: '—',
      estado: d.activo ? 'activo' : 'revocado',
    }));
  },
  async revokeDevice(id) { await action('revocar_equipo', id); },
  async log(): Promise<AdminEvent[]> {
    try {
      const [e, people] = await Promise.all([get<EntriesDto>('/v1/trust/entries?desde=0&limite=500'), get<PersonDto[]>('/v1/people')]);
      const n = nombres(people);
      return e.entradas
        .filter((x) => x.evento)
        .map((x) => ({ id: String(x.indice), cuando: fecha(x.evento!.ts), quien: n.get(x.evento!.actor) ?? x.evento!.actor, que: x.evento!.que }))
        .reverse();
    } catch {
      // Sin función de auditoría, custodia o administración el servidor no entrega el registro.
      return [];
    }
  },
  async syncKeys() {
    const r = await invoke<{ generadas: number; entregadas: number; esperando: number }>('keys_sync');
    const partes = [
      r.generadas > 0 && `${r.generadas} clave(s) de carpeta nueva(s) generada(s)`,
      r.entregadas > 0 && `${r.entregadas} entregada(s) cifrada(s) a otros equipos`,
      r.esperando > 0 && `${r.esperando} carpeta(s) esperando a que otro miembro te entregue su clave`,
    ].filter(Boolean);
    return partes.length ? `Claves de carpeta: ${partes.join('; ')}.` : null;
  },
  async verifyTrust() {
    const r = await invoke<{ estado: 'inicial' | 'consistente'; entradas: number; antes?: number }>('trust_check');
    return r.estado === 'inicial'
      ? `Registro NEXUS TRUST fijado en este equipo: ${r.entradas} entradas.`
      : r.antes === r.entradas
        ? `Registro NEXUS TRUST verificado en este equipo: sigue con ${r.entradas} entradas, sin cambios.`
        : `Registro NEXUS TRUST verificado en este equipo: pasó de ${r.antes} a ${r.entradas} entradas sin borrar ni reescribir nada.`;
  },
};

/** Equipo aún sin conectar: la consola ofrece registrarlo con el código de invitación. */
export const adminDisconnected: AdminService = {
  ...adminReal,
  disponible: false,
  async connect(url, codigo) {
    await invoke('server_connect', { url, codigo });
  },
};

export const serverStatus = () => invoke<{ conectado: boolean; url?: string }>('server_status');
