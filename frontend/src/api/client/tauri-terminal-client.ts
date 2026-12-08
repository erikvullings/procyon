import { Channel, invoke } from '@tauri-apps/api/core';

import type {
  TerminalAssistEvent,
  TerminalAssistFiles,
  TerminalAssistReply,
  TerminalAssistSkill,
  TerminalSavedSession,
} from '../../models';
import type { TerminalClient, TerminalEvent } from './terminal-client';

/** Desktop PTY IPC boundary; the browser host deliberately has no PTY implementation. */
export const tauriTerminalClient: TerminalClient = {
  open: async (location, columns, rows, output, shellIntegration) => {
    const channel = new Channel<TerminalEvent>();
    channel.onmessage = output;
    return invoke<string>('open_embedded_terminal', {
      location,
      columns,
      rows,
      shellIntegration,
      channel,
    });
  },
  close: (sessionId) => invoke<boolean>('close_embedded_terminal', { sessionId }),
  write: (sessionId, data) => invoke('write_embedded_terminal', { sessionId, data: [...data] }),
  resize: (sessionId, columns, rows) =>
    invoke('resize_embedded_terminal', { sessionId, columns, rows }),
  assist: (request, onEvent) => {
    if (onEvent === undefined) return invoke<TerminalAssistReply>('terminal_assist', { request });
    const events = new Channel<TerminalAssistEvent>();
    events.onmessage = onEvent;
    return invoke<TerminalAssistReply>('terminal_assist_stream', { request, events });
  },
  assistClose: (sessionId) => invoke<void>('terminal_assist_close', { sessionId }),
  assistCancel: (sessionId) => invoke<void>('terminal_assist_cancel', { sessionId }),
  assistSteer: (sessionId, text) => invoke<boolean>('terminal_assist_steer', { sessionId, text }),
  assistWithdraw: (sessionId, text) =>
    invoke<boolean>('terminal_assist_withdraw', { sessionId, text }),
  shellHistory: () => invoke<string[]>('terminal_shell_history'),
  assistSaved: () => invoke<TerminalSavedSession[]>('terminal_assist_saved_sessions'),
  assistResume: (savedId, sessionId) =>
    invoke<TerminalSavedSession | null>('terminal_assist_resume', { savedId, sessionId }),
  assistDeleteSaved: (savedId) => invoke<boolean>('terminal_assist_delete_saved', { savedId }),
  assistDescribe: (command, workingDirectory) =>
    invoke<string | null>('terminal_assist_describe_command', { command, workingDirectory }),
  assistQuestions: (sessionId) => invoke<string[]>('terminal_assist_questions', { sessionId }),
  assistFork: (sessionId, question, into) =>
    invoke<string | null>('terminal_assist_fork', { sessionId, question, into }),
  assistFiles: (root) => invoke<TerminalAssistFiles>('terminal_assist_files', { root }),
  assistSkills: (workingDirectory) =>
    invoke<TerminalAssistSkill[]>('terminal_assist_skills', { workingDirectory }),
  assistCompact: (sessionId) => invoke<void>('terminal_assist_compact', { sessionId }),
};
