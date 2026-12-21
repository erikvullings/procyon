//! The `FileManagerService` capability for the lessons the assistants learn (task 0410). The
//! learning, storing and scoring live in [`crate::agent::lessons`]; this is the settings gate and
//! the thin delegation the hosts call.

use fm_transport_dto::{
    AgentLessonDto, AgentLessonStatusDto, AgentLessonsDto, RememberAgentLessonRequestDto,
    SetAgentLessonStatusRequestDto,
};
use sendril_agent::lessons::LessonStatus;

use super::*;
use crate::agent::lessons::{Lessons, lessons_error};

impl FileManagerService {
    /// The lessons for a request, unless the person turned learning them off.
    pub(super) fn lessons(&self) -> Option<&Arc<Lessons>> {
        self.agent_lessons
            .setting_on()
            .then_some(&self.agent_lessons)
    }

    /// The lessons in the notes folder with their statistics. Listed while learning is off, too,
    /// so the person can still retire or delete them.
    pub async fn agent_lessons(&self) -> Result<AgentLessonsDto, ApplicationError> {
        crate::agent::lessons::list_dto(&self.agent_lessons)
            .await
            .map_err(lessons_error)
    }

    /// Activates or retires one lesson.
    pub async fn set_agent_lesson_status(
        &self,
        id: &str,
        request: SetAgentLessonStatusRequestDto,
    ) -> Result<AgentLessonDto, ApplicationError> {
        let status = match request.status {
            AgentLessonStatusDto::Proposed => LessonStatus::Proposed,
            AgentLessonStatusDto::Active => LessonStatus::Active,
            AgentLessonStatusDto::Retired => LessonStatus::Retired,
        };
        self.agent_lessons
            .set_status(id, status)
            .await
            .map(|stored| stored.to_dto())
            .map_err(lessons_error)
    }

    /// Deletes one lesson's note (to the trash).
    pub async fn delete_agent_lesson(&self, id: &str) -> Result<(), ApplicationError> {
        self.agent_lessons.delete(id).await.map_err(lessons_error)
    }

    /// "Remember this": an active lesson in the person's words, merged into a near-duplicate when
    /// there is one.
    pub async fn remember_agent_lesson(
        &self,
        request: RememberAgentLessonRequestDto,
    ) -> Result<AgentLessonDto, ApplicationError> {
        self.agent_lessons
            .remember(request.tool.as_deref(), &request.words)
            .await
            .map(|stored| stored.into_lesson().to_dto())
            .map_err(lessons_error)
    }
}
