import type { AutomationRule, RuleActivity, RuleDryRun } from '../../models';
import type { RuleClient } from './rule-client';

/** In-memory rules: enough to build and try the UI; nothing is watched. */
export class MockRuleClient implements RuleClient {
  private rules: AutomationRule[] = [];

  listRules(): Promise<AutomationRule[]> {
    return Promise.resolve(structuredClone(this.rules));
  }

  saveRule(rule: AutomationRule): Promise<AutomationRule> {
    const index = this.rules.findIndex((existing) => existing.id === rule.id);
    if (index < 0) this.rules.push(structuredClone(rule));
    else this.rules[index] = structuredClone(rule);
    return Promise.resolve(rule);
  }

  deleteRule(ruleId: string): Promise<void> {
    this.rules = this.rules.filter((rule) => rule.id !== ruleId);
    return Promise.resolve();
  }

  async importRules(document: string): Promise<AutomationRule[]> {
    const parsed = JSON.parse(document) as { rules?: AutomationRule[] };
    const added = (parsed.rules ?? []).map((rule) => ({
      ...rule,
      id: crypto.randomUUID(),
      enabled: false,
    }));
    for (const rule of added) await this.saveRule(rule);
    return added;
  }

  dryRunRule(_rule: AutomationRule): Promise<RuleDryRun> {
    return Promise.resolve({ files: [] });
  }

  ruleActivity(): Promise<RuleActivity[]> {
    return Promise.resolve([]);
  }
}
