use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspPosition {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspLocation {
    pub uri: String,
    pub range: LspRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LspLocationLink {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_selection_range: Option<LspRange>,
    pub target_uri: String,
    pub target_range: LspRange,
    pub target_selection_range: LspRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LspTextEdit {
    pub range: LspRange,
    pub new_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticSeverity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

impl Serialize for DiagnosticSeverity {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u8(*self as u8)
    }
}

impl<'de> Deserialize<'de> for DiagnosticSeverity {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = DiagnosticSeverity;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an integer between 1 and 4")
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                match value {
                    1 => Ok(DiagnosticSeverity::Error),
                    2 => Ok(DiagnosticSeverity::Warning),
                    3 => Ok(DiagnosticSeverity::Information),
                    4 => Ok(DiagnosticSeverity::Hint),
                    _ => Err(E::custom(format!("invalid diagnostic severity: {}", value))),
                }
            }
        }
        deserializer.deserialize_u64(Visitor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspDiagnostic {
    pub range: LspRange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<DiagnosticSeverity>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspHover {
    // Simplified hover structure
}

pub fn deserialize_bool_or_object<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum BoolOrObject {
        Bool(bool),
        Object(serde_json::Map<String, serde_json::Value>),
    }

    let opt = Option::<BoolOrObject>::deserialize(deserializer)?;
    match opt {
        Some(BoolOrObject::Bool(b)) => Ok(Some(b)),
        Some(BoolOrObject::Object(_map)) => {
            let _ = _map;
            Ok(Some(true))
        }
        None => Ok(None),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCapabilities {
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub document_formatting_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub document_range_formatting_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub definition_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub declaration_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub implementation_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub type_definition_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub references_provider: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_bool_or_object")]
    pub hover_provider: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcMessage {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_diagnostic_severity_serde() {
        assert_eq!(
            serde_json::to_string(&DiagnosticSeverity::Error).unwrap(),
            "1"
        );
        assert_eq!(
            serde_json::to_string(&DiagnosticSeverity::Hint).unwrap(),
            "4"
        );
        assert_eq!(
            serde_json::from_str::<DiagnosticSeverity>("1").unwrap(),
            DiagnosticSeverity::Error
        );
        assert_eq!(
            serde_json::from_str::<DiagnosticSeverity>("4").unwrap(),
            DiagnosticSeverity::Hint
        );
        assert!(serde_json::from_str::<DiagnosticSeverity>("5").is_err());
        assert!(serde_json::from_str::<DiagnosticSeverity>("\"Error\"").is_err());
    }
    #[test]
    fn test_server_capabilities_bool_or_object() {
        let sc: ServerCapabilities = serde_json::from_str("{}").unwrap();
        assert_eq!(sc.document_formatting_provider, None);
        let sc: ServerCapabilities =
            serde_json::from_str(r#"{"documentFormattingProvider": true}"#).unwrap();
        assert_eq!(sc.document_formatting_provider, Some(true));
        let sc: ServerCapabilities =
            serde_json::from_str(r#"{"documentFormattingProvider": false}"#).unwrap();
        assert_eq!(sc.document_formatting_provider, Some(false));
        let sc: ServerCapabilities =
            serde_json::from_str(r#"{"documentFormattingProvider": null}"#).unwrap();
        assert_eq!(sc.document_formatting_provider, None);
        let sc: ServerCapabilities =
            serde_json::from_str(r#"{"documentFormattingProvider": {"workDoneProgress": true}}"#)
                .unwrap();
        assert_eq!(sc.document_formatting_provider, Some(true));
    }
}
