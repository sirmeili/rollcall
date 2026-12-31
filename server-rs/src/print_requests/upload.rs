//! A model file that was uploaded and checked by the Python server's route, and waits for a
//! request to be saved with it. One that waits for a day is deleted there.

use serde_json::Value;
use uuid::Uuid;

use super::model_details::from_json;
use crate::answers::Failure;
use crate::python;
use crate::stock::Change;

pub struct Upload {
    id: String,
    /// JSON.
    pub model_details: Option<String>,
}

impl Upload {
    /// The upload with this ID, if this user made it. None: no ID was sent.
    pub async fn find(
        change: &mut Change,
        id: Option<Uuid>,
        user: i64,
    ) -> Result<Option<Self>, Failure> {
        let Some(id) = id else {
            return Ok(None);
        };
        let id = id.simple().to_string();
        let found = sqlx::query_scalar!(
            r#"SELECT model_details AS "model_details: String" FROM request_upload
               WHERE id = ? AND user_id = ?"#,
            id,
            user
        )
        .fetch_optional(&mut **change)
        .await?;
        let gone = || {
            let why = "That file's upload wasn't found. Upload it again.";
            Failure::InForm(vec![("file", why)])
        };
        let model_details = found.ok_or_else(gone)?;
        Ok(Some(Self { id, model_details }))
    }

    /// Make it the model file of a request. It waits no more, so nothing deletes it.
    pub async fn claim(&self, change: &mut Change, request: i64) -> Result<(), Failure> {
        // With no details this is `null`, as the Python server writes it.
        let details: Value = from_json(self.model_details.as_deref())?.unwrap_or_default();
        let details = python::json(&details);
        sqlx::query!(
            "UPDATE print_request
             SET file_stored_name = upload.stored_name, file_name = upload.file_name,
                 file_size = upload.size, file_sha256 = upload.sha256, file_kind = upload.kind,
                 model_details = ?
             FROM request_upload AS upload
             WHERE print_request.id = ? AND upload.id = ?",
            details,
            request,
            self.id
        )
        .execute(&mut **change)
        .await?;
        sqlx::query!("DELETE FROM request_upload WHERE id = ?", self.id)
            .execute(&mut **change)
            .await?;
        Ok(())
    }
}
