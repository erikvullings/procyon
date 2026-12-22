/** Servers found on the local network (task 0541). */

import type { NetworkHostsDto } from '../api/generated/models';

export type NetworkServiceKind = 'smb' | 'sftp' | 'ssh' | 'webDav' | 'webDavTls' | 'afp' | 'nfs';

/** What a service pre-fills in the connection editor. */
export interface NetworkConnectionPrefill {
  readonly protocol: 'sftp' | 'webdav';
  readonly host: string;
  readonly port: number;
  readonly path: string;
  readonly tls: boolean;
}

export interface NetworkService {
  readonly instance: string;
  readonly kind: NetworkServiceKind;
  readonly port?: number;
  readonly txt: Readonly<Record<string, string>>;
  /** Absent for kinds the operating system mounts (SMB, AFP, NFS). */
  readonly prefill?: NetworkConnectionPrefill;
}

export interface NetworkHost {
  readonly host: string;
  readonly name: string;
  readonly services: readonly NetworkService[];
}

export interface NetworkHosts {
  /** This host can browse the network at all (desktop, or a server run with `--enable-discovery`). */
  readonly available: boolean;
  /** The person switched discovery on in Settings. */
  readonly enabled: boolean;
  readonly hosts: readonly NetworkHost[];
}

/** Drops the nulls the generated DTOs use for absent fields. */
export function networkHostsFromDto(dto: NetworkHostsDto): NetworkHosts {
  return {
    available: dto.available,
    enabled: dto.enabled,
    hosts: dto.hosts.map((host) => ({
      host: host.host,
      name: host.name,
      services: host.services.map((service) => ({
        instance: service.instance,
        kind: service.kind,
        txt: service.txt ?? {},
        ...(service.port == null ? {} : { port: service.port }),
        ...(service.prefill == null
          ? {}
          : {
              prefill: {
                protocol: service.prefill.protocol === 'webdav' ? 'webdav' : 'sftp',
                host: service.prefill.host,
                port: service.prefill.port,
                path: service.prefill.path,
                tls: service.prefill.tls,
              },
            }),
      })),
    })),
  };
}
