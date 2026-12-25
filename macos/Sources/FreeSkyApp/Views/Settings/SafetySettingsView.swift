import FreeSkyKit
import SwiftUI

struct SafetySettingsView: View {
    @Bindable var viewModel: AppViewModel

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let locked = viewModel.areProtectedSettingsLocked
        let _ = viewModel.configRevision

        VStack(alignment: .leading, spacing: 16) {
            if locked {
                SettingsLockedNotice()
            }

            SettingsCard(
                title: Strings.Settings.Safety.heading,
                subtitle: Strings.Settings.Safety.intro
            ) {
                VStack(spacing: 12) {
                    safetyRow(
                        title: Strings.Settings.Safety.communicateTitle,
                        detail: Strings.Settings.Safety.communicateDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.communicate },
                            set: { next in viewModel.updateConfig { $0.safety.communicate = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.agreeTitle,
                        detail: Strings.Settings.Safety.agreeDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.agree },
                            set: { next in viewModel.updateConfig { $0.safety.agree = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.deleteTitle,
                        detail: Strings.Settings.Safety.deleteDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.delete },
                            set: { next in viewModel.updateConfig { $0.safety.delete = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.purchaseTitle,
                        detail: Strings.Settings.Safety.purchaseDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.purchase },
                            set: { next in viewModel.updateConfig { $0.safety.purchase = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.credentialTitle,
                        detail: Strings.Settings.Safety.credentialDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.credential },
                            set: { next in viewModel.updateConfig { $0.safety.credential = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.securityTitle,
                        detail: Strings.Settings.Safety.securityDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.security },
                            set: { next in viewModel.updateConfig { $0.safety.security = next } }
                        ),
                        palette: palette
                    )
                    Divider().overlay(palette.separator)

                    safetyRow(
                        title: Strings.Settings.Safety.privilegedTitle,
                        detail: Strings.Settings.Safety.privilegedDetail,
                        selection: Binding(
                            get: { viewModel.config.safety.privileged },
                            set: { next in viewModel.updateConfig { $0.safety.privileged = next } }
                        ),
                        palette: palette
                    )
                }
            }
            .disabled(locked)

            SettingsCard {
                VStack(alignment: .leading, spacing: 4) {
                    Toggle(Strings.Settings.Safety.unknownTargetsTitle, isOn: Binding(
                        get: { viewModel.config.safety.confirmUnknownTargets },
                        set: { next in viewModel.updateConfig { $0.safety.confirmUnknownTargets = next } }
                    ))
                    .font(.system(size: 13, weight: .medium))

                    Text(Strings.Settings.Safety.unknownTargetsDetail)
                        .font(.system(size: 12))
                        .foregroundStyle(palette.secondaryText)
                }
            }
            .disabled(locked)
        }
    }

    @ViewBuilder
    private func safetyRow(
        title: String,
        detail: String,
        selection: Binding<Decision>,
        palette: SurfacePalette
    ) -> some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(palette.primaryText)
                Text(detail)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            AdaptiveSegmentedControl(
                options: [
                    (Decision.allow, Strings.Settings.Safety.allow),
                    (Decision.automatic, Strings.Settings.Safety.automatic),
                    (Decision.confirm, Strings.Settings.Safety.confirm),
                    (Decision.deny, Strings.Settings.Safety.deny),
                ],
                selection: selection,
                accessibilityLabel: title,
                fitsLabels: true
            )
            .fixedSize()
        }
    }
}
