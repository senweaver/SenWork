// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { TranslationKey } from '../i18n'
import type { ScheduleDraft } from '../components/tasks/ScheduleForm'

export type TaskTemplate = {
  id: string
  icon: string
  nameKey: TranslationKey
  descriptionKey: TranslationKey
  promptKey: TranslationKey
  schedule?: Partial<ScheduleDraft>
}

export const TASK_TEMPLATES: TaskTemplate[] = [
  {
    id: 'daily_ai_news',
    icon: 'newspaper',
    nameKey: 'taskTemplates.dailyAiNews.name',
    descriptionKey: 'taskTemplates.dailyAiNews.description',
    promptKey: 'taskTemplates.dailyAiNews.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '09:00' },
  },
  {
    id: 'daily_english_words',
    icon: 'translate',
    nameKey: 'taskTemplates.englishWords.name',
    descriptionKey: 'taskTemplates.englishWords.description',
    promptKey: 'taskTemplates.englishWords.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '08:30' },
  },
  {
    id: 'bedtime_story',
    icon: 'nightlight',
    nameKey: 'taskTemplates.bedtimeStory.name',
    descriptionKey: 'taskTemplates.bedtimeStory.description',
    promptKey: 'taskTemplates.bedtimeStory.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '20:30' },
  },
  {
    id: 'weekly_work_report',
    icon: 'summarize',
    nameKey: 'taskTemplates.weeklyReport.name',
    descriptionKey: 'taskTemplates.weeklyReport.description',
    promptKey: 'taskTemplates.weeklyReport.prompt',
    schedule: { triggerType: 'cron', frequency: 'specificDays', time: '17:00', selectedDays: [5] },
  },
  {
    id: 'classic_movie',
    icon: 'movie',
    nameKey: 'taskTemplates.classicMovie.name',
    descriptionKey: 'taskTemplates.classicMovie.description',
    promptKey: 'taskTemplates.classicMovie.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '19:00' },
  },
  {
    id: 'history_today',
    icon: 'history_edu',
    nameKey: 'taskTemplates.historyToday.name',
    descriptionKey: 'taskTemplates.historyToday.description',
    promptKey: 'taskTemplates.historyToday.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '08:00' },
  },
  {
    id: 'daily_why',
    icon: 'lightbulb',
    nameKey: 'taskTemplates.dailyWhy.name',
    descriptionKey: 'taskTemplates.dailyWhy.description',
    promptKey: 'taskTemplates.dailyWhy.prompt',
    schedule: { triggerType: 'cron', frequency: 'daily', time: '10:00' },
  },
  {
    id: 'family_reminder',
    icon: 'family_restroom',
    nameKey: 'taskTemplates.familyReminder.name',
    descriptionKey: 'taskTemplates.familyReminder.description',
    promptKey: 'taskTemplates.familyReminder.prompt',
    schedule: { triggerType: 'cron', frequency: 'specificDays', time: '10:00', selectedDays: [0] },
  },
]
