{{- define "zenith-backend.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "zenith-backend.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- $name := default .Chart.Name .Values.nameOverride -}}
{{- if contains $name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{- define "zenith-backend.labels" -}}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
app.kubernetes.io/name: {{ include "zenith-backend.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "zenith-backend.selectorLabels" -}}
app.kubernetes.io/name: {{ include "zenith-backend.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "zenith-backend.runtimeSecretName" -}}
{{- if .Values.externalSecrets.enabled -}}
{{- .Values.externalSecrets.targetName -}}
{{- else -}}
{{- .Values.runtimeSecretName -}}
{{- end -}}
{{- end -}}

{{- define "zenith-backend.databaseClaimName" -}}
{{- if .Values.persistence.existingClaim -}}
{{- .Values.persistence.existingClaim -}}
{{- else -}}
{{- printf "%s-data" (include "zenith-backend.fullname" .) -}}
{{- end -}}
{{- end -}}

{{/* Environment shared by the API and worker. Names must match what the service reads. */}}
{{- define "zenith-backend.env" -}}
- name: DATABASE_URL
  valueFrom:
    secretKeyRef:
      name: {{ include "zenith-backend.runtimeSecretName" . }}
      key: {{ .Values.database.urlKey }}
- name: ZENITH_REDIS_URL
  valueFrom:
    secretKeyRef:
      name: {{ include "zenith-backend.runtimeSecretName" . }}
      key: {{ .Values.redis.urlKey }}
{{- if .Values.channelPool.enabled }}
- name: ZENITH_CHANNEL_ACCOUNTS
  valueFrom:
    secretKeyRef:
      name: {{ include "zenith-backend.runtimeSecretName" . }}
      key: {{ .Values.channelPool.accountsKey }}
      optional: true
- name: STELLAR_NETWORK_PASSPHRASE
  valueFrom:
    secretKeyRef:
      name: {{ include "zenith-backend.runtimeSecretName" . }}
      key: {{ .Values.channelPool.networkPassphraseKey }}
      optional: true
- name: ZENITH_CHANNEL_LEASE_TTL_SECS
  value: {{ .Values.channelPool.leaseTtlSecs | quote }}
- name: ZENITH_CHANNEL_SEQUENCE_RESERVATION_BATCH
  value: {{ .Values.channelPool.sequenceReservationBatch | quote }}
- name: ZENITH_CHANNEL_HEALTH_CHECK_INTERVAL_SECS
  value: {{ .Values.channelPool.healthCheckIntervalSecs | quote }}
- name: ZENITH_CHANNEL_MIN_XLM_RESERVE
  value: {{ .Values.channelPool.minXlmReserveStroops | quote }}
{{- end }}
{{- end -}}
