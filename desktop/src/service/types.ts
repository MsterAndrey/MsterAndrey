/**
 * Contrato entre la interfaz de NEXUS CUBE Desktop y el servicio local (Rust).
 *
 * Reglas de diseño (docs/17, ADR-0004, ADR-0008):
 * - La interfaz NUNCA recibe claves ni fragmentos de recuperación: sólo estados y resultados.
 * - Las operaciones con efecto (restaurar, compartir, exportar) devuelven un `PendingAction`
 *   que sólo se ejecuta tras `confirmWithWindowsHello` (biometría local, hash de la acción).
 * - CIPHER AI sólo puede llamar a `proposeRestore`: propone, nunca ejecuta.
 */

export type CheckState = 'ok' | 'accion' | 'bloqueante' | 'desconocido';

export interface DeviceStatus {
  equipo: string;
  windows: string;
  checks: Array<{ id: string; titulo: string; estado: CheckState; detalle: string }>;
  ultimaSincronizacion: string;
  modoSinConexionHasta: string | null;
}

export interface Member {
  nombre: string;
  rol: 'Socio' | 'Asociado' | 'Asistente';
}

export interface Compartment {
  id: string;
  tipo: 'cliente' | 'caso';
  nombre: string;
  archivos: number;
  estado: 'protegida' | 'sincronizando' | 'solo-lectura';
  // Campos que sólo existen con servidor de organización (aún no en la versión local):
  cliente?: string;
  miembros?: Member[];
  tamano?: string;
  retencion?: string;
  ultimaCopia?: string;
}

export interface FileVersion {
  nombre: string;
  modificado: string;
  version: number;
  /** Número de versiones guardadas. */
  versiones?: number;
  autor: string;
  tamano: string;
}

export interface ActivityEvent {
  id: string;
  cuando: string;
  quien: string;
  que: string;
  categoria: 'acceso' | 'copia' | 'aprobacion' | 'integridad' | 'seguridad';
  /** Índice de la hoja en el registro NEXUS TRUST (recibo verificable). */
  recibo: number;
}

export interface RestorePlan {
  compartmentId: string;
  compartimento: string;
  puntoEnElTiempo: string;
  archivos: Array<{ nombre: string; cambio: string }>;
  destino: string;
  /** Qué se ejecutará, en lenguaje claro. Es lo que la persona firma con Windows Hello. */
  resumen: string;
  /** Momento a restaurar (segundos Unix). Sólo en la versión real, validado por el motor. */
  at?: number;
  /** Explicación del modelo (orientativa; no se ejecuta nada de lo que diga). */
  explicacion?: string;
}

export interface SentinelAlert {
  id: number;
  ts: number;
  regla: string;
  severidad: 'media' | 'alta';
  carpeta: string;
  nombre_carpeta?: string | null;
  evidencia: { versiones: number; parecen_cifradas: number; cambios_de_formato: number; extensiones: Record<string, number>; ventana_s: number };
  explicacion: string;
  accion: 'congelada' | 'simulada' | 'propuesta' | 'solo_aviso' | 'suprimida';
  atendida: boolean;
}

export interface SentinelStatus {
  alertas: SentinelAlert[];
  /** [id de carpeta, nombre, desde (unix)] */
  congeladas: [string, string | null, number][];
  simulacion: boolean;
}

export interface AiStatus {
  configurado: boolean;
  nombre?: string;
  endpoint?: string;
  modelo?: string;
}

export interface PendingAction {
  id: string;
  /** Huella (hash) de la acción literal que se confirma. */
  huella: string;
  descripcion: string;
}

export interface RestoreResult {
  restaurados: number;
  carpeta: string;
  recibo?: number;
  /** Ruta de la carpeta nueva con lo recuperado (versión real). */
  ubicacion?: string;
  noPresentes?: number;
}

export interface NexusService {
  /** 'demostracion': datos ficticios. 'real': cifrado real con el motor local y el TPM. */
  readonly modo: 'demostracion' | 'real';
  unlockWithWindowsHello(): Promise<{ usuario: string; organizacion: string }>;
  lock(): Promise<void>;
  deviceStatus(): Promise<DeviceStatus>;
  listCompartments(): Promise<Compartment[]>;
  createCompartment(nombre: string, tipo: Compartment['tipo']): Promise<Compartment>;
  /** Abre el selector de archivos y los cifra en la carpeta. Devuelve cuántos se añadieron. */
  addFiles(compartmentId: string): Promise<number>;
  listFiles(compartmentId: string): Promise<FileVersion[]>;
  recentActivity(): Promise<ActivityEvent[]>;
  verifyAuditLog(): Promise<{ resumen: string }>;
  /** Restaura una carpeta tal como estaba en `at`, en una carpeta nueva. Pide Windows Hello en el servicio. */
  restoreAt(compartmentId: string, at: Date, etiqueta: string): Promise<RestoreResult>;
  /** Abre en el Explorador la carpeta con lo recuperado (sólo versión real). */
  reveal?(ubicacion: string): Promise<void>;
  /** NEXUS SENTINEL en este equipo. Sólo en la versión real. */
  sentinelStatus?(): Promise<SentinelStatus>;
  /** Descongelar: el motor pide Windows Hello. */
  sentinelUnfreeze?(id: string): Promise<void>;
  sentinelFreeze?(id: string): Promise<void>;
  /** Suprime las acciones automáticas sobre la carpeta (1 a 72 h, con motivo; Windows Hello en el motor). */
  sentinelSuppress?(id: string, horas: number, motivo: string): Promise<void>;
  sentinelAck?(alerta: number): Promise<void>;
  /** Estado del modelo local de CIPHER AI («Jarvis»). Sólo en la versión real. */
  aiStatus?(): Promise<AiStatus>;
  /** Conecta CIPHER AI con un modelo que se ejecuta en este equipo. Devuelve los modelos disponibles. */
  configureAi?(nombre: string, endpoint: string, modelo: string): Promise<string[]>;
  /** Única operación disponible para CIPHER AI. Propone; no modifica nada. */
  proposeRestore(peticion: string): Promise<RestorePlan>;
  prepareRestore(plan: RestorePlan): Promise<PendingAction>;
  confirmWithWindowsHello(action: PendingAction): Promise<RestoreResult>;
}
