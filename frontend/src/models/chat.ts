import type {
  ChatConversationDto,
  ChatConversationSummaryDto,
  ChatFailureDto,
  ChatMessageDto,
  ChatReplyEventDto,
  ChatReplyRequestDto,
  ChatRoleDto,
  ChatSkillDto,
  FileApprovalAnswerDto,
  FileApprovalDecisionDto,
  FileApprovalDto,
  RenameChatConversationRequestDto,
  TerminalAssistFilesDto,
} from '../api/generated/models';

/** Saved chat conversations and replies (task 0324). Conversations stay on this machine. */
export type {
  ChatConversationDto as ChatConversation,
  ChatConversationSummaryDto as ChatConversationSummary,
  ChatFailureDto as ChatFailure,
  ChatMessageDto as ChatMessage,
  ChatReplyEventDto as ChatReplyEvent,
  ChatReplyRequestDto as ChatReplyRequest,
  ChatRoleDto as ChatRole,
  ChatSkillDto as ChatSkill,
  FileApprovalAnswerDto as FileApprovalAnswer,
  FileApprovalDecisionDto as FileApprovalDecision,
  FileApprovalDto as FileApproval,
  RenameChatConversationRequestDto as RenameChatConversationRequest,
  TerminalAssistFilesDto as ChatFiles,
};
