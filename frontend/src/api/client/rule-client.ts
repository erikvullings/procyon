import type { AutomationRule, RuleActivity, RuleDryRun } from '../../models';

/** Automation rules (task 0533). They run in the host, not in this window. */
export interface RuleClient {
  listRules(): Promise<AutomationRule[]>;
  saveRule(rule: AutomationRule): Promise<AutomationRule>;
  deleteRule(ruleId: string): Promise<void>;
  /** Adds the rules of an exported document, disabled. */
  importRules(document: string): Promise<AutomationRule[]>;
  /** What the rule would do with what is there now; nothing is changed. */
  dryRunRule(rule: AutomationRule): Promise<RuleDryRun>;
  /** Newest first. */
  ruleActivity(): Promise<RuleActivity[]>;
}
