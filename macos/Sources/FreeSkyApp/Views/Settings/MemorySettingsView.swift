import FreeSkyKit
import SwiftUI

/// What FreeSky knows about the owner, for them to read, change and take away.
struct MemorySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var draft = ""
    /// The core has not answered yet to what is to be added.
    @State private var isAdding = false
    @State private var isForgetting = false
    @Environment(\.undoManager) private var undoManager

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                Toggle(isOn: viewModel.binding(\.memory.enabled)) {
                    RowLabel(Strings.Memory.enabled, Strings.Memory.enabledDetail)
                }
            }
            Section {
                if viewModel.memory.isEmpty {
                    Text(Strings.Memory.nothing).foregroundStyle(.explanation)
                }
                ForEach(viewModel.memory) { MemoryRow(viewModel: viewModel, entry: $0) }
                HStack(spacing: 8) {
                    TextField(Strings.Memory.new, text: $draft, prompt: Text(Strings.Memory.example))
                        .labelsHidden()
                        .textFieldStyle(.roundedBorder)
                        .onSubmit(add)
                    Button(Strings.Memory.add, action: add).disabled(MemoryEntry.trimmed(draft).isEmpty)
                }
                .onChange(of: draft) { draft = MemoryEntry.shortened(draft) }
                if let refusal = viewModel.memoryRefusal {
                    Trouble(refusal)
                }
            } header: {
                Text(Strings.Memory.known)
            } footer: {
                Text(Strings.Memory.knownDetail).foregroundStyle(.explanation)
            }
            if !viewModel.memory.isEmpty {
                Section {
                    LabeledContent(Strings.Memory.forgetTitle) {
                        Button(Strings.Memory.forget) { isForgetting = true }
                    }
                }
            }
        }
        .disabled(viewModel.areProtectedSettingsLocked)
        .confirmationDialog(Strings.Memory.forgetQuestion, isPresented: $isForgetting) {
            Button(Strings.Memory.forgetNow, role: .destructive) {
                viewModel.resetMemory()
                // Or Command Z would bring one of them back.
                undoManager?.removeAllActions(withTarget: viewModel)
            }
        } message: {
            Text(Strings.Memory.forgetDetail)
        }
        // Not before it is there: if it is refused, nothing of it is lost.
        .onChange(of: viewModel.memoryRevision) {
            if isAdding, viewModel.memoryRefusal == nil { draft = "" }
            isAdding = false
        }
        .onDisappear { viewModel.dismissMemoryRefusal() }
    }

    private func add() {
        guard !MemoryEntry.trimmed(draft).isEmpty else { return }
        isAdding = true
        viewModel.saveMemory(id: nil, text: draft)
    }
}

/// Text that can be changed where it stands looks like a field once the pointer or the keyboard comes to it.
private struct WrittenInPlace: ViewModifier {
    let isWriting: Bool
    @State private var isPointerHere = false
    @Environment(\.isEnabled) private var isEnabled

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        content
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            .background(shape.fill(Color.primary.opacity(isEnabled && (isWriting || isPointerHere) ? 0.06 : 0)))
            .overlay(shape.strokeBorder(Color.ownersAccent, lineWidth: isWriting ? 2 : 0))
            .onPointer { isPointerHere = $0 }
            // The words stay in line with those around them.
            .padding(.horizontal, -6)
            .padding(.vertical, -3)
    }
}

private struct MemoryRow: View {
    let viewModel: AppViewModel
    let entry: MemoryEntry
    @State private var draft: String
    /// The core has not answered yet to what was written here.
    @State private var isSaving = false
    @FocusState private var isWriting: Bool
    @Environment(\.undoManager) private var undoManager

    init(viewModel: AppViewModel, entry: MemoryEntry) {
        self.viewModel = viewModel
        self.entry = entry
        _draft = State(initialValue: entry.text)
    }

    var body: some View {
        HStack(spacing: 10) {
            // Below the field with room for its edge.
            VStack(alignment: .leading, spacing: 5) {
                TextField(Strings.Memory.entry, text: $draft, axis: .vertical)
                    .labelsHidden()
                    .textFieldStyle(.plain)
                    .lineLimit(1...5)
                    .focused($isWriting)
                    .modifier(WrittenInPlace(isWriting: isWriting))
                    .onSubmit(save)
                    .onExitCommand {
                        draft = entry.text
                        isWriting = false
                    }
                if entry.learned {
                    Text(Strings.Memory.learned).font(.caption).foregroundStyle(.explanation)
                }
            }
            Button(role: .destructive, action: remove) {
                Image(systemName: "minus.circle.fill").frame(width: 24, height: 24)
            }
            .buttonStyle(.round)
            .foregroundStyle(.explanation)
            .help(Strings.Memory.remove)
            .accessibilityLabel("\(Strings.Memory.remove): \(entry.text)")
        }
        // As everywhere on the Mac, what was written counts when the owner goes on to something else.
        .onChange(of: isWriting) { if !isWriting { save() } }
        .onDisappear(perform: save)
        // The window stays when it is closed, and nothing in it disappears.
        .onChange(of: viewModel.areSettingsOpen) { if !viewModel.areSettingsOpen { save() } }
        .onChange(of: draft) { draft = MemoryEntry.shortened(draft) }
        // Also when it is the old text once more, because the change was refused. But an answer to another
        // row must not take away what is being written in this one.
        .onChange(of: viewModel.memoryRevision) {
            if isSaving || !isWriting { draft = entry.text }
            isSaving = false
        }
    }

    private func save() {
        // It may have been taken away, and that ends the writing, too.
        guard viewModel.memory.contains(entry), !viewModel.areProtectedSettingsLocked else { return }
        let written = MemoryEntry.trimmed(draft)
        guard written != entry.text else { return }
        // Taking it away is what the button is for.
        guard !written.isEmpty else { return draft = entry.text }
        isSaving = true
        viewModel.saveMemory(id: entry.id, text: written)
    }

    /// One click is easily made: Command Z brings it back.
    private func remove() {
        let (text, learned) = (entry.text, entry.learned)
        viewModel.removeMemory(id: entry.id)
        undoManager?.registerUndo(withTarget: viewModel) { viewModel in
            MainActor.assumeIsolated {
                // The core would refuse it now, and the entry would be lost.
                guard !viewModel.areProtectedSettingsLocked else { return NSSound.beep() }
                viewModel.saveMemory(id: nil, text: text, learned: learned)
            }
        }
    }
}
