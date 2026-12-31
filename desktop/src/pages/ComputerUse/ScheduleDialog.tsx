// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import { NewTaskModal } from '../../components/tasks/NewTaskModal'

type ScheduleDialogProps = {
  name: string
  onClose: () => void
}

export function ScheduleDialog({ name, onClose }: ScheduleDialogProps) {
  return (
    <NewTaskModal
      open
      onClose={onClose}
      initialComputer={{ name: `computer: ${name}`, recording: name }}
    />
  )
}

export default ScheduleDialog
