func acknowledgeAppRevision(
  _ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement
) -> Bool {
  exact_session_acknowledge(session, &ack)
}

func publishAppDialogStack(_ session: UnsafeMutableRawPointer, _ open: [UInt32]) -> Bool {
  open.withUnsafeBufferPointer {
    exact_worker_set_presented_dialogs(session, $0.baseAddress, $0.count) >= 0
  }
}

func queryAppNativeDecisionAllowed(
  _ session: UnsafeMutableRawPointer, _ reqId: UInt64, _ nodeId: UInt32
) -> Bool? { nil }

func applyWorkerDialog(_ host: SessionView, _ update: AppWindowUpdates.Update) {
  guard let dialogs = host.dialogHostStorage as? MacDialogHost else { return }
  if update.request == 0 {
    dialogs.applyDialogCommands([
      MacDialogCommand(
        target: update.arg, action: update.value, generation: update.generation,
        source: update.source, sourceGeneration: update.sourceGeneration)
    ])
  } else {
    dialogs.resolveClose(
      update.arg, request: update.request, generation: update.generation, allowed: update.value != 0
    )
  }
}
