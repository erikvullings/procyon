import { pairDevice } from './generated/file-manager-api';
import { setSessionToken } from './session-token';

/**
 * Exchanges the one-time code `fm-server` printed at startup for a device token and stores it
 * (task 0521). Rejects when the server refuses the code.
 */
export async function pairWithCode(code: string, deviceName: string): Promise<void> {
  const response = await pairDevice({ code, deviceName });
  if (response.status !== 200) throw new Error('pairing rejected');
  setSessionToken(response.data.token);
}
