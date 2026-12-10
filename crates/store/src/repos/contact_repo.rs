use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::ContactRow;
use get_hired_core::types::{Contact, Id};

pub struct ContactRepo;

impl ContactRepo {
    /// Insert or replace a contact.
    pub async fn upsert(pool: &Pool<Sqlite>, contact: &Contact) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT OR REPLACE INTO contacts
            (id, name, email, linkedin, twitter, role, company, notes)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"#,
        )
        .bind(contact.id.to_string())
        .bind(&contact.name)
        .bind(&contact.email)
        .bind(&contact.linkedin)
        .bind(&contact.twitter)
        .bind(&contact.role)
        .bind(&contact.company)
        .bind(&contact.notes)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Link a contact to an opportunity.
    pub async fn link_to_opportunity(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
        contact_id: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT OR IGNORE INTO opportunity_contacts (opportunity_id, contact_id) VALUES (?1, ?2)",
        )
        .bind(opportunity_id)
        .bind(contact_id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Fetch all contacts linked to an opportunity.
    pub async fn for_opportunity(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
    ) -> Result<Vec<Contact>, StoreError> {
        let rows = sqlx::query_as::<_, ContactRow>(
            r#"SELECT c.* FROM contacts c
            INNER JOIN opportunity_contacts oc ON oc.contact_id = c.id
            WHERE oc.opportunity_id = ?1"#,
        )
        .bind(opportunity_id)
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| Contact {
                id: uuid::Uuid::parse_str(&r.id)
                    .map(Id)
                    .unwrap_or_else(|_| Id::new()),
                name: r.name,
                email: r.email,
                linkedin: r.linkedin,
                twitter: r.twitter,
                role: r.role,
                company: r.company,
                notes: r.notes,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::OpportunityRepo;
    use crate::Database;
    use get_hired_core::types::{Opportunity, SourceKind};

    #[tokio::test]
    async fn test_contact_link_and_query() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Backend Eng", "BoltDB", SourceKind::HackerNews);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();

        let mut c = Contact::new("John Founder");
        c.email = Some("john@boltdb.io".to_string());
        c.role = Some("CTO".to_string());

        ContactRepo::upsert(db.pool(), &c).await.unwrap();
        ContactRepo::link_to_opportunity(db.pool(), &opp.id.to_string(), &c.id.to_string())
            .await
            .unwrap();

        let linked = ContactRepo::for_opportunity(db.pool(), &opp.id.to_string())
            .await
            .unwrap();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].email.as_deref(), Some("john@boltdb.io"));

        db.close().await;
    }
}
