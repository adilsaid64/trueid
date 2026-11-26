use crate::domain::{Embedding, EnrollmentRecord, MethodId, PipelineFingerprint, TemplateBundle};
use crate::ports::MethodError;

const MAGIC: &[u8; 4] = b"TID1";

/// Face-private encoding of embedding templates. The application treats the bytes as opaque.
pub(crate) fn encode_templates(templates: &[Embedding]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(templates.len() as u32).to_le_bytes());
    for template in templates {
        out.extend_from_slice(&(template.dim() as u32).to_le_bytes());
        for value in template.as_slice() {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

pub(crate) fn decode_templates(payload: &[u8]) -> Result<Vec<Embedding>, MethodError> {
    if payload.len() < 8 || &payload[..4] != MAGIC {
        return Err(MethodError::new(
            "store",
            "face enrollment payload is not a TID1 record",
        ));
    }
    let count = u32::from_le_bytes(payload[4..8].try_into().expect("4 bytes")) as usize;
    let mut offset = 8;
    let mut templates = Vec::with_capacity(count);
    for _ in 0..count {
        if offset + 4 > payload.len() {
            return Err(MethodError::new("store", "truncated face enrollment"));
        }
        let dim =
            u32::from_le_bytes(payload[offset..offset + 4].try_into().expect("4 bytes")) as usize;
        offset += 4;
        let bytes = dim
            .checked_mul(4)
            .ok_or_else(|| MethodError::new("store", "face enrollment dimension overflow"))?;
        if offset + bytes > payload.len() {
            return Err(MethodError::new("store", "truncated face enrollment"));
        }
        let mut values = Vec::with_capacity(dim);
        for _ in 0..dim {
            let word: [u8; 4] = payload[offset..offset + 4].try_into().expect("4 bytes");
            values.push(f32::from_le_bytes(word));
            offset += 4;
        }
        templates.push(Embedding::new(values));
    }
    if offset != payload.len() {
        return Err(MethodError::new(
            "store",
            "trailing bytes in face enrollment",
        ));
    }
    Ok(templates)
}

/// Build the face payload for a pre-method template file.
pub fn enrollment_from_legacy_bundle(
    method: MethodId,
    bundle: &TemplateBundle,
) -> EnrollmentRecord {
    EnrollmentRecord {
        method_id: method,
        pipeline_id: bundle.pipeline.as_ref().map(PipelineFingerprint::token),
        payload: encode_templates(&bundle.templates),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_templates() {
        let templates = vec![
            Embedding::new(vec![1.0, -0.5]),
            Embedding::new(vec![0.25, 0.75]),
        ];
        let decoded = decode_templates(&encode_templates(&templates)).unwrap();
        assert_eq!(decoded, templates);
    }
}
