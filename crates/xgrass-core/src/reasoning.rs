//! Per-model reasoning-effort resolution.
//!
//! A model's selectable levels come from the generated catalog, unless the
//! stored route declares its own `reasoningEfforts` for that model. Resolution
//! happens before a request: it validates the user's choice against the exact
//! model and hands the adapter the protocol's wire spelling.
//!
//! The rules mirror DSH's pi-ai adapter: omitting `reasoning` means the model
//! offers no effort control; a catalog model without `off` has no implied
//! default; a declared level outside the resolved list is refused, never
//! clamped.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::ThinkingLevel;
use crate::provider_catalog;

/// Every thinking level, in escalation order. Mirrors the generated catalog
/// and DSH `THINKING_LEVELS`; an unknown key in a stored dict is refused.
pub const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The display label for a level id.
pub fn level_name(id: &str) -> &'static str {
    match id {
        "off" => "Off",
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "XHigh",
        "max" => "Max",
        _ => "Unknown",
    }
}

/// A stored per-model override of the catalog's reasoning levels.
///
/// Absent inherits the catalog (a hand-declared model then does not reason);
/// `false` forces reasoning off even where the catalog supports it; a dict
/// lists the offered picker ids and the wire spelling each one sends. `off`
/// may store `null`, which sends nothing and lets the protocol apply its own
/// off behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModelReasoningEfforts {
    /// `false` disables reasoning; `true` is not a valid declaration.
    Disabled(bool),
    /// Picker id to wire spelling, in declaration order.
    Levels(BTreeMap<String, Option<String>>),
}

/// One selectable level: the id the picker stores and the wire spelling sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningEffort {
    pub id: String,
    pub name: String,
    /// Protocol spelling; absent means the id itself. A declared `off` with no
    /// wire keeps this absent, and no effort travels with the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wire: Option<String>,
}

/// The resolved effort menu and the level the next request carries.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedReasoning {
    /// Selectable levels in escalation order; empty means no effort control.
    pub efforts: Vec<ReasoningEffort>,
    /// The level a request naming none runs at, when the model supports `off`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// The chosen level id after applying the request or the default.
    #[serde(skip)]
    pub selected: Option<String>,
    /// The wire spelling to send; `None` means send no effort.
    #[serde(skip)]
    pub wire: Option<String>,
}

impl ResolvedReasoning {
    /// Whether the model offers any reasoning level at all.
    pub fn has_reasoning(&self) -> bool {
        !self.efforts.is_empty()
    }

    /// One-step drop used by a no-progress recovery. `max→high`, or `high→low`
    /// when the model offers `low`. Off and the lowest non-off level stay put.
    pub fn lower_from_selected(&self) -> Option<(String, Option<String>)> {
        let selected = self.selected.as_deref()?;
        let has = |id: &str| self.efforts.iter().any(|effort| effort.id == id);
        let next = match selected {
            "max" if has("high") => "high",
            "high" if has("low") => "low",
            _ => return None,
        };
        let effort = self.efforts.iter().find(|effort| effort.id == next)?;
        Some((effort.id.clone(), effort.wire.clone()))
    }

    /// Policy the agent loop sends, including the one allowed recovery drop.
    pub fn to_request_policy(
        &self,
        explicit: bool,
        supports_explicit_toggle: bool,
    ) -> xgrass_harness::llm::ReasoningRequestPolicy {
        let lower = self.lower_from_selected();
        xgrass_harness::llm::ReasoningRequestPolicy {
            explicit,
            selected_id: self.selected.clone(),
            wire: self.wire.clone(),
            lower_id: lower.as_ref().map(|(id, _)| id.clone()),
            lower_wire: lower.and_then(|(_, wire)| wire),
            supports_explicit_toggle,
        }
    }
}

/// Official DeepSeek Chat Completions host. Gateways and substring matches
/// do not count.
pub fn is_official_deepseek_completions(route: &xgrass_harness::llm::ProviderRoute) -> bool {
    xgrass_harness::reasoning_guard::is_official_deepseek_completions(route)
}

fn wire_for(efforts: &[ReasoningEffort], id: &str) -> Option<String> {
    efforts
        .iter()
        .find(|effort| effort.id == id)
        .and_then(|effort| {
            // Off with no wire is the protocol's own off state: nothing travels.
            if effort.id == "off" {
                effort.wire.clone()
            } else {
                effort.wire.clone().or_else(|| Some(effort.id.clone()))
            }
        })
}

fn catalog_efforts(reasoning: &provider_catalog::CatalogReasoning) -> Vec<ReasoningEffort> {
    reasoning
        .efforts
        .iter()
        .map(|effort| ReasoningEffort {
            id: effort.id.clone(),
            name: effort.name.clone(),
            wire: effort.wire.clone(),
        })
        .collect()
}

/// Build the offered levels from a stored override dict, refusing declarations
/// the adapter could not send.
fn declared_efforts(
    provider: &str,
    model: &str,
    dict: &BTreeMap<String, Option<String>>,
) -> Result<Vec<ReasoningEffort>, String> {
    let unknown: Vec<&str> = dict
        .keys()
        .map(String::as_str)
        .filter(|key| !THINKING_LEVELS.contains(key))
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "模型 {provider}/{model} 的 reasoningEfforts 含未知等级：{}；可选：{}",
            unknown.join(", "),
            THINKING_LEVELS.join(", ")
        ));
    }
    if dict.is_empty() {
        return Err(format!(
            "模型 {provider}/{model} 的 reasoningEfforts 为空；请声明等级、设为 false，或留空以继承目录"
        ));
    }
    let mut efforts = Vec::new();
    for level in THINKING_LEVELS {
        let Some(value) = dict.get(level) else {
            continue;
        };
        let wire = match value {
            Some(text) if !text.trim().is_empty() => Some(text.clone()),
            Some(_) => {
                return Err(format!(
                    "模型 {provider}/{model} 的 reasoningEfforts.{level} 不能为空字符串"
                ))
            }
            None if level == "off" => None,
            None => {
                return Err(format!(
                    "模型 {provider}/{model} 的 reasoningEfforts.{level} 需要填写发送给协议的字符串"
                ))
            }
        };
        efforts.push(ReasoningEffort {
            id: level.to_string(),
            name: level_name(level).to_string(),
            wire,
        });
    }
    if !efforts.iter().any(|effort| effort.id != "off") {
        return Err(format!(
            "模型 {provider}/{model} 的 reasoningEfforts 只有 off；请至少声明一个思考等级，或设为 false"
        ));
    }
    Ok(efforts)
}

/// Whether a protocol accepts only its own level names as wire values.
fn levels_only(api: &str) -> bool {
    matches!(api, "google-generative-ai" | "google-vertex")
}

/// The levels a levels-only protocol accepts, each sent under its own name.
const LEVELS_ONLY: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];

/// Check a stored override before it is persisted, mirroring DSH
/// `validateReasoningEfforts`.
pub fn validate_override(
    provider: &str,
    model: &str,
    api: &str,
    efforts: Option<&ModelReasoningEfforts>,
) -> Result<(), String> {
    match efforts {
        None | Some(ModelReasoningEfforts::Disabled(false)) => Ok(()),
        Some(ModelReasoningEfforts::Disabled(true)) => Err(format!(
            "模型 {provider}/{model} 的 reasoningEfforts 只能是 false 或等级表"
        )),
        Some(ModelReasoningEfforts::Levels(dict)) => {
            let declared = declared_efforts(provider, model, dict)?;
            if levels_only(api) {
                let outside = declared.iter().find(|effort| {
                    !LEVELS_ONLY.contains(&effort.id.as_str())
                        || effort.wire.as_deref() != Some(effort.id.as_str())
                });
                if let Some(effort) = outside {
                    return Err(format!(
                        "模型 {provider}/{model} 的协议 {api} 只接受 {}，且每个等级以自身名称发送；\
                         请移除 {:?} 或把它写成同名值",
                        LEVELS_ONLY.join(" / "),
                        effort.id
                    ));
                }
            }
            Ok(())
        }
    }
}

/// Resolve the exact model's selectable levels and the level to send.
///
/// `requested` is `None` when the user never chose a level: the model's default
/// applies, or no effort travels when the model has no `off`.
/// @param provider - provider route id.
/// @param model - exact model id.
/// @param override_efforts - the stored row's `reasoningEfforts`, when any.
/// @param requested - the explicitly stored level, when one was chosen.
/// @returns the resolved menu and wire spelling.
/// @throws when the request names a level the model does not offer.
pub fn resolve(
    provider: &str,
    model: &str,
    override_efforts: Option<&ModelReasoningEfforts>,
    requested: Option<ThinkingLevel>,
) -> Result<ResolvedReasoning, String> {
    let efforts = match override_efforts {
        None => provider_catalog::model(provider, model)
            .and_then(|entry| entry.reasoning.as_ref())
            .map(catalog_efforts)
            .unwrap_or_default(),
        Some(ModelReasoningEfforts::Disabled(false)) => Vec::new(),
        Some(ModelReasoningEfforts::Disabled(true)) => {
            return Err(format!(
                "模型 {provider}/{model} 的 reasoningEfforts 只能是 false 或等级表"
            ))
        }
        Some(ModelReasoningEfforts::Levels(dict)) => declared_efforts(provider, model, dict)?,
    };

    if efforts.is_empty() {
        return match requested {
            None | Some(ThinkingLevel::Off) => Ok(ResolvedReasoning::default()),
            Some(level) => Err(format!(
                "模型 {provider}/{model} 不支持思考等级 \"{}\"",
                level.as_str()
            )),
        };
    }

    let default_effort = efforts
        .iter()
        .any(|effort| effort.id == "off")
        .then(|| "off".to_string());

    let selected = match requested {
        None => default_effort.clone(),
        Some(level) => {
            let id = level.as_str();
            if !efforts.iter().any(|effort| effort.id == id) {
                return Err(format!(
                    "模型 {provider}/{model} 不支持思考等级 \"{id}\"；可选：{}",
                    efforts
                        .iter()
                        .map(|effort| effort.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            Some(id.to_string())
        }
    };

    let wire = selected.as_deref().and_then(|id| wire_for(&efforts, id));

    Ok(ResolvedReasoning {
        efforts,
        default_effort,
        selected,
        wire,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_model_without_reasoning_offers_nothing() {
        let resolved = resolve("amazon-bedrock", "amazon.nova-lite-v1:0", None, None).unwrap();
        assert!(!resolved.has_reasoning());
        assert!(resolved.selected.is_none());
        assert!(resolve(
            "amazon-bedrock",
            "amazon.nova-lite-v1:0",
            None,
            Some(ThinkingLevel::High)
        )
        .is_err());
    }

    #[test]
    fn catalog_off_is_the_implied_default() {
        let resolved = resolve("amazon-bedrock", "anthropic.claude-haiku-5-5", None, None).unwrap();
        assert!(resolved.has_reasoning());
        assert_eq!(resolved.default_effort.as_deref(), Some("off"));
        assert_eq!(resolved.selected.as_deref(), Some("off"));
        assert!(resolved.wire.is_none());
    }

    #[test]
    fn catalog_without_off_has_no_default() {
        let resolved = resolve("anthropic", "claude-fable-5", None, None).unwrap();
        assert!(resolved.has_reasoning());
        assert!(resolved.default_effort.is_none());
        assert!(resolved.selected.is_none());
        assert!(resolved.wire.is_none());
    }

    #[test]
    fn an_unknown_requested_level_is_refused() {
        let error = resolve(
            "anthropic",
            "claude-fable-5",
            None,
            Some(ThinkingLevel::Max),
        );
        // claude-fable-5 maps max explicitly, so it is offered.
        assert!(error.is_ok());
        let error = resolve(
            "amazon-bedrock",
            "amazon.nova-2-lite-v1:0",
            None,
            Some(ThinkingLevel::Max),
        )
        .unwrap_err();
        assert!(error.contains("不支持"));
    }

    #[test]
    fn declared_levels_send_their_wire_spelling() {
        let dict = BTreeMap::from([
            ("off".to_string(), None),
            ("high".to_string(), Some("ultra".to_string())),
        ]);
        let resolved = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict)),
            Some(ThinkingLevel::High),
        )
        .unwrap();
        assert_eq!(resolved.selected.as_deref(), Some("high"));
        assert_eq!(resolved.wire.as_deref(), Some("ultra"));
    }

    #[test]
    fn declared_off_without_a_wire_sends_nothing() {
        let dict = BTreeMap::from([
            ("off".to_string(), None),
            ("high".to_string(), Some("high".to_string())),
        ]);
        let resolved = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict)),
            None,
        )
        .unwrap();
        assert_eq!(resolved.selected.as_deref(), Some("off"));
        assert!(resolved.wire.is_none());
    }

    #[test]
    fn false_strips_catalog_reasoning() {
        let resolved = resolve(
            "anthropic",
            "claude-fable-5",
            Some(&ModelReasoningEfforts::Disabled(false)),
            None,
        )
        .unwrap();
        assert!(!resolved.has_reasoning());
    }

    #[test]
    fn validation_rejects_empty_and_off_only_dicts() {
        assert!(validate_override(
            "custom",
            "m",
            "openai-completions",
            Some(&ModelReasoningEfforts::Levels(BTreeMap::new())),
        )
        .is_err());
        let off_only = BTreeMap::from([("off".to_string(), None)]);
        assert!(validate_override(
            "custom",
            "m",
            "openai-completions",
            Some(&ModelReasoningEfforts::Levels(off_only)),
        )
        .is_err());
    }

    #[test]
    fn max_drops_to_high_and_high_drops_to_low_when_offered() {
        let dict = BTreeMap::from([
            ("off".to_string(), None),
            ("low".to_string(), Some("low".to_string())),
            ("high".to_string(), Some("high".to_string())),
            ("max".to_string(), Some("max".to_string())),
        ]);
        let max = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict.clone())),
            Some(ThinkingLevel::Max),
        )
        .unwrap();
        assert_eq!(
            max.lower_from_selected(),
            Some(("high".into(), Some("high".into())))
        );
        let high = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict.clone())),
            Some(ThinkingLevel::High),
        )
        .unwrap();
        assert_eq!(
            high.lower_from_selected(),
            Some(("low".into(), Some("low".into())))
        );
        let low = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict)),
            Some(ThinkingLevel::Low),
        )
        .unwrap();
        assert!(low.lower_from_selected().is_none());
    }

    #[test]
    fn high_without_low_does_not_drop() {
        let dict = BTreeMap::from([
            ("off".to_string(), None),
            ("high".to_string(), Some("high".to_string())),
            ("max".to_string(), Some("max".to_string())),
        ]);
        let high = resolve(
            "custom",
            "think",
            Some(&ModelReasoningEfforts::Levels(dict)),
            Some(ThinkingLevel::High),
        )
        .unwrap();
        assert!(high.lower_from_selected().is_none());
    }

    #[test]
    fn google_levels_must_be_sent_under_their_own_name() {
        let renamed = BTreeMap::from([("high".to_string(), Some("ultra".to_string()))]);
        assert!(validate_override(
            "gemini",
            "m",
            "google-generative-ai",
            Some(&ModelReasoningEfforts::Levels(renamed)),
        )
        .is_err());
        let renamed = BTreeMap::from([("high".to_string(), Some("high".to_string()))]);
        assert!(validate_override(
            "gemini",
            "m",
            "google-generative-ai",
            Some(&ModelReasoningEfforts::Levels(renamed)),
        )
        .is_ok());
    }
}
