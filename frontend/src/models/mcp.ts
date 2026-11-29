import type { McpServerStateDto, McpServerStatusDto } from '../api/generated/models';

/** MCP tool servers of the agent (task 0370). Secrets are references to the credential store. */
export type { McpServerStateDto as McpServerState, McpServerStatusDto as McpServerStatus };

/** A secret value of a server: the variable or header it is for, and its credential reference. */
export interface McpSecretSetting {
  readonly name: string;
  readonly secret: string;
}

/** How a server is reached. */
export type McpTransportSettings =
  | {
      readonly kind: 'stdio';
      readonly command: string;
      readonly args: readonly string[];
      readonly env: readonly McpSecretSetting[];
    }
  | {
      readonly kind: 'http';
      readonly url: string;
      readonly headers: readonly McpSecretSetting[];
    };

/** One configured MCP server. A new one is off and untrusted. */
export interface McpServerSettings {
  readonly name: string;
  readonly transport: McpTransportSettings;
  readonly enabled: boolean;
  readonly trusted: boolean;
  /** Seconds a call may stay silent before it is given up; progress starts the wait over. */
  readonly callTimeoutSeconds: number;
}
